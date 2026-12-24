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
//! Update 107 (testnet, Dec 3 to 5, 2026): both testnet sites had one `--node`, and the move
//! after failed reads went from that node to the same node ("moved from X to X"), so they never
//! read again. Now `NodePlan` picks a node other than the current one: the next one in the list,
//! else the public resolver; after the list and the resolver were both tried in one outage, the
//! list starts again. On a test network Skip ahead goes to the node's newest block (its sink): a
//! backlog of 41 hours can't be read on a slow node, and nothing on a test network matters.
//! Mainnet keeps the pruning point, so as little as possible is skipped.
//!
//! Update 109 (Testnet-10, Dec 21 to 23, 2026, about 1,000 transactions a second): a site whose
//! node didn't answer in time ("node_not_answering") could not be skipped ahead, because the
//! saved spot was still in the node's history; it took 36 hours until it wasn't. On a test network
//! Skip ahead now also opens when no page was read for a few minutes, or when the newest
//! transaction read is more than ten minutes old, and it moves every plan (they then share one
//! read, see `reader.rs`). Mainnet keeps its rule: only a plan behind the node's history skips.
//! `/v1/health` says how far behind the reader is (`lag_s`) and whether Skip ahead is open
//! (`can_skip`).
//!
//! Update 110 (kaspass.app, Dec 24, 2026, the day 109 went on): "no page was read for a few
//! minutes" was only counted once a plan carried the `node_not_answering` label, and a plan gets
//! that label after three failed reads. The site's three plans stood at three different spots, so
//! a round was three pages of 60 seconds each and every plan failed once a round: the label was
//! due after nine or ten minutes, and the watchdog restarted the site at ten, every time. Skip
//! ahead never opened. Now:
//! - the count is what it says: the time since the last page was read, or since the site started
//!   (`last_page_ms`, `stuck_label`). After three minutes without one, a test site says
//!   `node_not_answering` in `/v1/health` and Skip ahead is open, whatever the failed reads were
//!   called and however many there were;
//! - a skip the creator approved isn't lost to the watchdog: while it waits for the reader's next
//!   round (a minute for each plan whose page times out), the watchdog leaves the site running,
//!   for at most `SKIP_HOLD_MS` (`skip_holds`). While it waits, Skip ahead is closed, and a second
//!   request gets the same answer without asking the node again.
//!
//! Mainnet is unchanged: only a plan behind the node's history can skip.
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
    /// Pages in a row that timed out (update 107), and whether that was said this outage.
    pub timeouts: u32,
    pub said_timeouts: bool,
}

static STATE: std::sync::Mutex<Option<HashMap<String, LevelState>>> = std::sync::Mutex::new(None);
static SKIP: std::sync::Mutex<Option<kaspa_consensus_core::Hash>> = std::sync::Mutex::new(None);
/// When the creator approved the skip that is waiting (wall clock, ms). Update 110.
static SKIP_AT_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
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

/// Pages in a row that time out before the log says so (update 107).
pub const TIMEOUTS_BEFORE_SAYING: u32 = 3;

/// A page the node didn't answer in time (our own 60 s limit, or the RPC client's).
pub fn is_timeout(msg: &str) -> bool {
    let m = msg.to_lowercase();
    m.contains("took over") && m.contains("to answer") || m.contains("timeout") || m.contains("timed out")
}

/// After a failed read: when the last few pages from the same spot all timed out, the line to log
/// (once per outage), with the page's start, for the next diagnosis. No smaller page can be asked
/// for (see the top of this file).
pub fn page_failed(level: &str, msg: &str, start: &str) -> Option<String> {
    with(|m| {
        let st = m.entry(level.to_string()).or_default();
        if !is_timeout(msg) {
            st.timeouts = 0;
            return None;
        }
        st.timeouts += 1;
        if st.timeouts < TIMEOUTS_BEFORE_SAYING || st.said_timeouts {
            return None;
        }
        st.said_timeouts = true;
        Some(format!(
            "chain: plan {}: {} pages in a row from {start} timed out. The node may be too slow for pages this far back; no smaller page can be asked for (no call the reader uses takes a limit). Saying this once per outage.",
            short(level),
            st.timeouts
        ))
    })
}

fn short(id: &str) -> &str {
    &id[..id.len().min(12)]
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

/// Whether this plan's saved spot is out of the node's history.
pub fn is_behind(level: &str) -> bool {
    with(|m| m.get(level).is_some_and(|s| s.error == Some(BEHIND)))
}

/// When the newest transaction the reader has read was mined (ms), or the wall clock at the last
/// page that reached the newest block. 0 until a page was read.
static NEWEST_READ_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// After every page: how new what was read is.
pub fn note_page(newest_block_ms: Option<i64>, caught_up: bool, now_ms: i64) {
    if caught_up {
        NEWEST_READ_MS.store(now_ms, std::sync::atomic::Ordering::Relaxed);
    } else if let Some(t) = newest_block_ms {
        NEWEST_READ_MS.store(t, std::sync::atomic::Ordering::Relaxed);
    }
}

/// How far behind the network the reader is (ms), if a page was read since the site started.
pub fn lag_ms(now_ms: i64) -> Option<i64> {
    match NEWEST_READ_MS.load(std::sync::atomic::Ordering::Relaxed) {
        0 => None,
        t => Some((now_ms - t).max(0)),
    }
}

/// On a test network: no page read for this long means stuck (shorter than the watchdog's ten
/// minutes, which restarts the site and with it this count).
pub const STUCK_NO_NODE_MS: i64 = 3 * 60 * 1000;
/// On a test network: the newest transaction read being this old means the site isn't keeping up.
pub const STUCK_LAG_MS: i64 = 10 * 60 * 1000;

/// Whether Skip ahead is open (the rule by itself, for tests). Mainnet: only behind the node's
/// history. A test network also: the node hasn't answered for a few minutes, or the reader is
/// more than ten minutes behind.
pub fn skip_open(mainnet: bool, behind: bool, no_node_since_ms: Option<i64>, lag_ms: Option<i64>, now_ms: i64) -> bool {
    if behind {
        return true;
    }
    if mainnet {
        return false;
    }
    no_node_since_ms.is_some_and(|t| now_ms - t >= STUCK_NO_NODE_MS) || lag_ms.is_some_and(|l| l >= STUCK_LAG_MS)
}

/// When the last page was read (wall clock, ms): the site's start until the first one. None
/// before the reader has started. Update 110.
pub fn last_page_ms() -> Option<i64> {
    match LAST_PROGRESS.load(std::sync::atomic::Ordering::Relaxed) {
        0 => None,
        t => Some(t),
    }
}

/// The reader's trouble and since when, as `/v1/health` shows it (the rule by itself, for tests).
/// Update 110: a test site that hasn't read a page for `STUCK_NO_NODE_MS` says
/// `node_not_answering`, since the last page it read, even when no plan carries that label yet
/// (a plan gets it after `FAILS_BEFORE_SWITCH` failed reads, and one failed read can take a
/// minute for each plan). A label a plan already carries, and everything on mainnet, stay as
/// they are.
pub fn stuck_label(mainnet: bool, err: Option<&'static str>, since_ms: Option<i64>, last_page_ms: Option<i64>, now_ms: i64) -> (Option<&'static str>, Option<i64>) {
    if mainnet || err.is_some() {
        return (err, since_ms);
    }
    match last_page_ms {
        Some(t) if now_ms - t >= STUCK_NO_NODE_MS => (Some(NO_NODE), Some(since_ms.map_or(t, |s| s.min(t)))),
        _ => (err, since_ms),
    }
}

/// For `/v1/health` and Skip ahead: the reader's trouble right now, and since when.
pub fn health_now(mainnet: bool, now_ms: i64) -> (Option<&'static str>, Option<i64>) {
    let (err, since) = health();
    stuck_label(mainnet, err, since, last_page_ms(), now_ms)
}

/// Whether the creator may skip ahead now. Closed while an approved skip waits for the reader.
pub fn can_skip(mainnet: bool, now_ms: i64) -> bool {
    if skip_waiting().is_some() {
        return false;
    }
    let (err, since) = health_now(mainnet, now_ms);
    skip_open(mainnet, err == Some(BEHIND), if err == Some(NO_NODE) { since } else { None }, lag_ms(now_ms), now_ms)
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

/// The longest an approved skip keeps the watchdog from restarting the site. The reader takes
/// the skip at the start of its next round, and a round of pages that time out is a minute for
/// each plan, so this covers a site with a dozen plans; after it the watchdog is the last resort
/// again (a reader that never comes round is hung).
pub const SKIP_HOLD_MS: i64 = 15 * 60 * 1000;

/// How long the node gets to say where a skip goes (its newest block, or the oldest it keeps).
pub const SKIP_POINT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// Whether a waiting skip keeps the watchdog away (the rule by itself, for tests).
pub fn skip_holds(waiting: bool, approved_ms: i64, now_ms: i64) -> bool {
    waiting && now_ms - approved_ms < SKIP_HOLD_MS
}

/// The skip the creator approved that the reader hasn't taken yet, if any.
pub fn skip_waiting() -> Option<kaspa_consensus_core::Hash> {
    *SKIP.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the watchdog should leave the site running for a waiting skip (update 110): a restart
/// would lose the skip, and the site would be stuck again without the creator knowing.
pub fn skip_holds_now(now_ms: i64) -> bool {
    skip_holds(skip_waiting().is_some(), SKIP_AT_MS.load(std::sync::atomic::Ordering::Relaxed), now_ms)
}

/// The skip ahead the creator approved, taken by the reader at the start of its next round.
pub fn take_skip() -> Option<kaspa_consensus_core::Hash> {
    SKIP.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Whether the one-hour message is due now (true once per outage).
pub fn warn_due(idle_ms: i64) -> bool {
    idle_ms >= WARN_AFTER_MS && !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed)
}

/// Where to move after failed reads.
#[derive(Debug, PartialEq, Clone)]
pub enum Target {
    /// A node from the `--node` list.
    Node(String),
    /// The public resolver, which picks a node (retried until it's another than the current one).
    Resolver,
}

/// Which node to move to after failed reads (update 107). Always another than the current one:
/// the next in the `--node` list not yet tried in this outage, else the public resolver; once the
/// list and the resolver were both tried, the list starts again. `reset` after a good read.
#[derive(Debug, Default, Clone)]
pub struct NodePlan {
    nodes: Vec<String>,
    tried: Vec<String>,
    resolver_tried: bool,
}

impl NodePlan {
    pub fn new(nodes: Vec<String>) -> Self {
        NodePlan { nodes, ..Default::default() }
    }

    /// A read worked: the outage is over, so the next one starts from the list again.
    pub fn reset(&mut self) {
        self.tried.clear();
        self.resolver_tried = false;
    }

    /// The node to try instead of `current`, and why (for the log).
    pub fn next(&mut self, current: &str) -> (Target, &'static str) {
        if !self.tried.iter().any(|n| n == current) {
            self.tried.push(current.to_string());
        }
        if let Some(n) = self.untried_after(current) {
            self.tried.push(n.clone());
            return (Target::Node(n), "the next node in the --node list");
        }
        if !self.resolver_tried {
            self.resolver_tried = true;
            let why = if self.nodes.is_empty() {
                "no --node list, so the public resolver picks another node"
            } else if self.nodes.iter().all(|n| n == current) {
                "the --node list has no other node, so the public resolver picks one"
            } else {
                "every node in the --node list was tried in this outage, so the public resolver picks one"
            };
            return (Target::Resolver, why);
        }
        // The list and the resolver were both tried: start the list again.
        self.reset();
        self.tried.push(current.to_string());
        if let Some(n) = self.untried_after(current) {
            self.tried.push(n.clone());
            return (Target::Node(n), "the --node list and the public resolver were both tried; starting the list again");
        }
        self.resolver_tried = true;
        (Target::Resolver, "no other node in the --node list; asking the public resolver again")
    }

    /// The first list entry after `current` (in list order, wrapping) that isn't `current` and
    /// wasn't tried in this outage.
    fn untried_after(&self, current: &str) -> Option<String> {
        let len = self.nodes.len();
        let start = self.nodes.iter().position(|n| n == current).map(|i| i + 1).unwrap_or(0);
        (0..len).map(|k| &self.nodes[(start + k) % len]).find(|n| *n != current && !self.tried.contains(n)).cloned()
    }
}

/// How many times the resolver is asked for a node other than the current one.
pub const RESOLVER_TRIES: usize = 6;

/// The log line after a move. Never "moved from X to X": if the same node came back (it can't by
/// `NodePlan` and the resolver check, but the log must not say it moved), it says so plainly.
pub fn moved_line(from: &str, to: &str, why: &str) -> String {
    if from == to {
        format!("chain: still on {to}; no other node answered ({why})")
    } else {
        format!("chain: moved from {from} to {to} ({why})")
    }
}

/// Where Skip ahead moves the saved spot (update 107).
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum SkipTo {
    /// The node's newest block (test networks: nothing there matters, and a long backlog can't be
    /// read on a slow node).
    Tip,
    /// The oldest block the node keeps (mainnet: as little skipped as possible).
    PruningPoint,
}

pub fn skip_to(mainnet: bool) -> SkipTo {
    if mainnet { SkipTo::PruningPoint } else { SkipTo::Tip }
}

impl SkipTo {
    pub fn as_str(self) -> &'static str {
        match self {
            SkipTo::Tip => "tip",
            SkipTo::PruningPoint => "pruning_point",
        }
    }
    fn words(self) -> &'static str {
        match self {
            SkipTo::Tip => "the node's newest block (a test network: nothing in the gap matters)",
            SkipTo::PruningPoint => "the node's oldest kept block (as little skipped as possible)",
        }
    }
}

#[derive(Deserialize)]
pub struct SkipRequest {
    session: String,
}

/// `POST /v1/creator/skip-ahead {session}`: only while the site is behind the node's history, or,
/// on a test network, stuck (update 109, `can_skip`). Moves the saved spot to the node's oldest
/// kept block on mainnet, or its newest block on a test network (update 107). Payments in the gap
/// won't show.
pub(super) async fn creator_skip(State(s): State<AppState>, Json(req): Json<SkipRequest>) -> Result<Json<serde_json::Value>, ApiError> {
    let who = creator_of(&s, &req.session)?;
    let mainnet = s.card.network == "mainnet";
    let kind = skip_to(mainnet);
    // Update 110: a skip is already on its way to the reader. Same answer, nothing asked twice.
    if let Some(to) = skip_waiting() {
        return Ok(Json(serde_json::json!({ "ok": true, "to": to.to_string(), "to_kind": kind.as_str(), "waiting": true })));
    }
    if !can_skip(mainnet, wall_ms()) {
        return Err(bad("this site isn't behind the network; nothing to skip"));
    }
    // While pages time out the reader holds the node connection for up to a minute at a time, so
    // this can take that long to answer. The question itself is bounded (update 110), so a node
    // that answers nothing can't keep the connection from the reader.
    let to = {
        let chain = s.chain.lock().await;
        match tokio::time::timeout(SKIP_POINT_TIMEOUT, crate::skip_point(&chain, kind)).await {
            Ok(Ok(to)) => to,
            Ok(Err(e)) => return Err((StatusCode::SERVICE_UNAVAILABLE, format!("the node didn't say where to skip to ({e}); try again in a minute"))),
            Err(_) => return Err((StatusCode::SERVICE_UNAVAILABLE, "the node took too long to say where to skip to; try again in a minute".to_string())),
        }
    };
    SKIP_AT_MS.store(wall_ms(), std::sync::atomic::Ordering::Relaxed);
    *SKIP.lock().unwrap_or_else(|e| e.into_inner()) = Some(to);
    let line = format!("{} skip ahead approved by the creator ({who}): the saved spot moves to {} {to}; payments before it won't show", utc_iso(wall_ms()), kind.words());
    eprintln!("chain: {line}");
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(s.home.join("chain-skips.log")) {
        let _ = writeln!(f, "{line}");
    }
    Ok(Json(serde_json::json!({ "ok": true, "to": to.to_string(), "to_kind": kind.as_str() })))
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

    fn s(x: &str) -> String {
        x.to_string()
    }

    #[test]
    fn one_node_list_moves_to_the_resolver_not_back_to_itself() {
        // 106 went from electron-10 to electron-10 here (its next_node on a one-entry list).
        let e = "wss://electron-10.example/kaspa/testnet-10/wrpc/borsh";
        let mut p = NodePlan::new(vec![s(e)]);
        let (t, why) = p.next(e);
        assert_eq!(t, Target::Resolver);
        assert!(why.contains("no other node"), "{why}");
        // The resolver's node fails too: back to the list.
        assert_eq!(p.next("wss://resolver-node").0, Target::Node(s(e)));
        // And the pinned one fails again: the resolver again, never the same node.
        assert_eq!(p.next(e).0, Target::Resolver);
    }

    #[test]
    fn two_node_list_moves_to_the_other_then_the_resolver_then_starts_again() {
        let mut p = NodePlan::new(vec![s("wss://a"), s("wss://b")]);
        assert_eq!(p.next("wss://a").0, Target::Node(s("wss://b")));
        let (t, why) = p.next("wss://b");
        assert_eq!(t, Target::Resolver);
        assert!(why.contains("every node"), "{why}");
        let (t, why) = p.next("wss://r");
        assert_eq!(t, Target::Node(s("wss://a")));
        assert!(why.contains("starting the list again"), "{why}");
        assert_eq!(p.next("wss://a").0, Target::Node(s("wss://b")));
        // A good read ends the outage: the next one starts from the list.
        p.reset();
        assert_eq!(p.next("wss://b").0, Target::Node(s("wss://a")));
    }

    #[test]
    fn no_list_always_asks_the_resolver_and_a_strange_current_starts_at_the_top() {
        let mut p = NodePlan::new(vec![]);
        assert_eq!(p.next("wss://x").0, Target::Resolver);
        assert_eq!(p.next("wss://y").0, Target::Resolver);
        let mut p = NodePlan::new(vec![s("wss://a"), s("wss://b")]);
        assert_eq!(p.next("wss://other").0, Target::Node(s("wss://a")));
    }

    #[test]
    fn the_move_line_names_two_different_nodes() {
        let l = moved_line("wss://a", "wss://b", "the next node in the --node list");
        assert!(l.contains("moved from wss://a to wss://b"), "{l}");
        let same = moved_line("wss://a", "wss://a", "x");
        assert!(!same.contains("moved from"), "{same}");
    }

    #[test]
    fn skip_ahead_goes_to_now_on_test_networks_and_to_the_pruning_point_on_mainnet() {
        assert_eq!(skip_to(false), SkipTo::Tip);
        assert_eq!(skip_to(true), SkipTo::PruningPoint);
        assert_eq!(SkipTo::Tip.as_str(), "tip");
        assert_eq!(SkipTo::PruningPoint.as_str(), "pruning_point");
    }

    #[test]
    fn three_page_timeouts_in_a_row_are_said_once_with_the_start() {
        let lv = "timeouts-test";
        let t = "the node took over 60 s to answer; trying again";
        assert_eq!(page_failed(lv, t, "abc123"), None);
        assert_eq!(page_failed(lv, "WebSocket is not connected", "abc123"), None, "a dropped link breaks the run");
        assert_eq!(page_failed(lv, t, "abc123"), None);
        assert_eq!(page_failed(lv, "RPC request timeout", "abc123"), None);
        let line = page_failed(lv, t, "abc123").expect("said on the third in a row");
        assert!(line.contains("abc123") && line.contains("3 pages in a row"), "{line}");
        assert_eq!(page_failed(lv, t, "abc123"), None, "once per outage");
        read_ok(lv);
        for _ in 0..2 {
            assert_eq!(page_failed(lv, t, "def456"), None);
        }
        assert!(page_failed(lv, t, "def456").is_some(), "a new outage says it again");
        read_ok(lv);
    }

    #[test]
    fn recognises_the_pruned_error() {
        assert!(is_behind_history("RPC Server (remote error) -> cannot find header 8b36ec748ed6"));
        assert!(!is_behind_history("WebSocket is not connected"));
    }
}
