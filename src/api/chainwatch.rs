//! The chain reader can't get stuck quietly again (update 105).
//!
//! What happened on testnet, Dec 1 to 3, 2026: the public node link kept dropping, so two sites
//! stopped reading; after about 41 hours their saved spot fell out of the nodes' history ("cannot
//! find header"), and the watchdog restarted them about 130 times without saying why. So:
//! - after a few failed reads in a row the reader moves to another node (`next_node`, then
//!   `crate::connect_other`), and says which in the log;
//! - a saved spot the node no longer has is a named state: logged once, shown in `/v1/health`
//!   (`error`, `behind_since_ms`), and the watchdog leaves the site running (a restart can't fix it);
//! - only the creator can skip ahead (`POST /v1/creator/skip-ahead`, two presses in the
//!   dashboard): the saved spot moves to the node's oldest kept block, and payments in the gap
//!   won't show;
//! - after an hour without a read the creator gets one message (Telegram or Discord, if linked),
//!   and the dashboard always shows a banner (it reads `/v1/health`).
//!
//! Smaller reads while behind: none of the node's calls the reader uses takes a limit
//! (`get_virtual_chain_from_block` and its v2 take only a confirmation count, `get_blocks` only a
//! low hash), so a page is as big as the node makes it. The reader's own bound is MAX_PAGES pages
//! a round, after which passes and progress are refreshed.

use super::*;

/// Failed reads in a row before moving to another node.
pub const FAILS_BEFORE_SWITCH: u32 = 3;
/// No read for this long: the creator is told once.
pub const WARN_AFTER_MS: i64 = 60 * 60 * 1000;

pub const BEHIND: &str = "behind_node_history";
pub const NO_NODE: &str = "node_not_answering";

#[derive(Clone, Default, Debug, PartialEq)]
pub struct LevelState {
    pub error: Option<&'static str>,
    /// When reads started failing (wall clock, ms).
    pub behind_since_ms: Option<i64>,
    pub fails: u32,
}

static STATE: std::sync::Mutex<Option<HashMap<String, LevelState>>> = std::sync::Mutex::new(None);
static SKIP: std::sync::Mutex<Option<kaspa_consensus_core::Hash>> = std::sync::Mutex::new(None);
static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn with<T>(f: impl FnOnce(&mut HashMap<String, LevelState>) -> T) -> T {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

/// The node no longer has the saved spot's history (testnet nodes keep about 41 hours).
pub fn is_behind_history(msg: &str) -> bool {
    let m = msg.to_lowercase();
    m.contains("cannot find header") || m.contains("cannot find block") && m.contains("pruned")
}

/// What the reader should do after a failed read.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// Log the error as before and try again.
    Retry,
    /// Several failed reads in a row: move to another node.
    Switch,
    /// The saved spot fell out of the node's history: say so once.
    SayBehind,
    /// Still behind: nothing new to say.
    Quiet,
}

pub fn read_failed(level: &str, msg: &str, now_ms: i64) -> Next {
    with(|m| {
        let st = m.entry(level.to_string()).or_default();
        st.behind_since_ms.get_or_insert(now_ms);
        if is_behind_history(msg) {
            let first = st.error != Some(BEHIND);
            st.error = Some(BEHIND);
            return if first { Next::SayBehind } else { Next::Quiet };
        }
        st.fails += 1;
        if st.fails >= FAILS_BEFORE_SWITCH {
            st.error = Some(NO_NODE);
        }
        if st.fails % FAILS_BEFORE_SWITCH == 0 {
            Next::Switch
        } else {
            Next::Retry
        }
    })
}

pub fn read_ok(level: &str) {
    with(|m| {
        m.remove(level);
    });
    if all_ok() {
        WARNED.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

fn all_ok() -> bool {
    with(|m| m.values().all(|s| s.error.is_none() && s.fails == 0))
}

/// For `/v1/health`: the worst state of any plan, and since when reads have failed.
pub fn health() -> (Option<&'static str>, Option<i64>) {
    with(|m| {
        let err = if m.values().any(|s| s.error == Some(BEHIND)) { Some(BEHIND) } else { m.values().find_map(|s| s.error) };
        (err, m.values().filter_map(|s| s.behind_since_ms).min())
    })
}

/// One plan's state (tests run side by side, so they look at their own plan only).
#[cfg(test)]
pub fn error_of(level: &str) -> Option<&'static str> {
    with(|m| m.get(level).and_then(|s| s.error))
}

/// Plans whose saved spot the node no longer has.
pub fn behind_levels() -> Vec<String> {
    with(|m| m.iter().filter(|(_, s)| s.error == Some(BEHIND)).map(|(k, _)| k.clone()).collect())
}

/// The watchdog restarts a hung site; a site behind the node's history isn't hung, and a restart
/// would only repeat the same failure.
pub fn watchdog_may_restart() -> bool {
    behind_levels().is_empty()
}

/// The skip ahead the creator approved, taken by the reader at the start of its next round.
pub fn take_skip() -> Option<kaspa_consensus_core::Hash> {
    SKIP.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Whether the one-hour message is due now (true once per outage).
pub fn warn_due(idle_ms: i64) -> bool {
    idle_ms >= WARN_AFTER_MS && !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed)
}

/// The next node in the `--node` list after `current` (the first if `current` isn't in it), or
/// None without a list (then any other public node).
pub fn next_node(nodes: &[String], current: &str) -> Option<String> {
    if nodes.is_empty() {
        return None;
    }
    let i = nodes.iter().position(|n| n == current).map(|i| (i + 1) % nodes.len()).unwrap_or(0);
    Some(nodes[i].clone())
}

#[derive(Deserialize)]
pub struct SkipRequest {
    session: String,
}

/// `POST /v1/creator/skip-ahead {session}`: only while the site is behind the node's history.
/// Moves the saved spot to the node's oldest kept block. Payments in the gap won't show.
pub(super) async fn creator_skip(State(s): State<AppState>, Json(req): Json<SkipRequest>) -> Result<Json<serde_json::Value>, ApiError> {
    let who = creator_of(&s, &req.session)?;
    if behind_levels().is_empty() {
        return Err(bad("this site isn't behind the network; nothing to skip"));
    }
    let to = s.chain.lock().await.pruning_point().await.map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, format!("the node didn't say where its history starts ({e}); try again in a minute")))?;
    *SKIP.lock().unwrap_or_else(|e| e.into_inner()) = Some(to);
    let line = format!("{} skip ahead approved by the creator ({who}): the saved spot moves to the node's oldest kept block {to}; payments before it won't show", utc_iso(wall_ms()));
    eprintln!("chain: {line}");
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(s.home.join("chain-skips.log")) {
        let _ = writeln!(f, "{line}");
    }
    Ok(Json(serde_json::json!({ "ok": true, "to": to.to_string() })))
}

/// Tells the creator once that the site hasn't read the chain for an hour.
pub(super) async fn warn_creator(s: &AppState, idle_ms: i64) {
    let behind = !behind_levels().is_empty();
    let text = if behind {
        "⚠️ Your KasPass site fell too far behind the network to catch up. Open your dashboard: it can skip ahead (payments in the gap won't show).".to_string()
    } else {
        format!("⚠️ Your KasPass site hasn't read the chain for {} minutes. New members may not show until it does; it keeps trying other nodes.", idle_ms / 60_000)
    };
    alerts::dm_creator(s, &text).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_stuck_state_once_and_keeps_the_site_running() {
        let lv = "behind-test";
        assert_eq!(read_failed(lv, "cannot find header 36d7517de469", 1000), Next::SayBehind);
        assert_eq!(read_failed(lv, "cannot find header 36d7517de469", 6000), Next::Quiet);
        assert_eq!(read_failed(lv, "cannot find header 36d7517de469", 11000), Next::Quiet);
        assert!(behind_levels().contains(&lv.to_string()));
        assert!(!watchdog_may_restart());
        let (err, since) = health();
        assert_eq!(err, Some(BEHIND));
        assert!(since.is_some_and(|t| t <= 1000));
        read_ok(lv);
        assert!(!behind_levels().contains(&lv.to_string()));
    }

    #[test]
    fn switches_node_after_failed_reads_in_a_row() {
        let lv = "switch-test";
        assert_eq!(read_failed(lv, "WebSocket is not connected", 1), Next::Retry);
        assert_eq!(read_failed(lv, "WebSocket is not connected", 2), Next::Retry);
        assert_eq!(read_failed(lv, "WebSocket is not connected", 3), Next::Switch);
        assert_eq!(error_of(lv), Some(NO_NODE));
        read_ok(lv);
        assert_eq!(read_failed(lv, "the node took over 60 s", 4), Next::Retry);
        read_ok(lv);
    }

    #[test]
    fn rotates_through_the_node_list() {
        let n = vec!["wss://a".to_string(), "wss://b".to_string()];
        assert_eq!(next_node(&n, "wss://a").as_deref(), Some("wss://b"));
        assert_eq!(next_node(&n, "wss://b").as_deref(), Some("wss://a"));
        assert_eq!(next_node(&n, "wss://other").as_deref(), Some("wss://a"));
        assert_eq!(next_node(&[], "wss://a"), None);
    }

    #[test]
    fn recognises_the_pruned_error() {
        assert!(is_behind_history("RPC Server (remote error) -> cannot find header 8b36ec748ed6"));
        assert!(!is_behind_history("WebSocket is not connected"));
    }
}
