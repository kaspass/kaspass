//! Who paid for each payment, and what that makes it (update 105).
//!
//! - **Your own wallets** (`own-wallets.json`): the creator's list of extra wallets that are theirs
//!   (a buying wallet, say). The creator wallet and the backup wallet always count, by owner hash,
//!   so they need no entry. A payment from any of them is the creator's own KAS: a gift
//!   (`gift_from_you`) or their own test buy (`own_test`), never a sale. Changing the list relabels
//!   past payments; nothing on chain changes.
//! - **Payers** (`payers.json`): the wallet that funded each payment, read from the transaction's
//!   inputs. The node's block calls carry no input addresses in the block reader we use
//!   (`get_blocks` gives inputs as outpoints only; `get_virtual_chain_from_block_v2` at High
//!   verbosity could include each input's coin, but it returns every accepted transaction in full,
//!   roughly doubling what each read pulls on mainnet). So each payment is looked up once from the
//!   public API (`api.kaspa.org` on mainnet, `api-tn10.kaspa.org` on testnet, previous outputs
//!   resolved) and saved on disk; the same transaction is never asked for twice once it answered.
//!   Until then the change output's guess (the indexer's `payer`) stands. If the API is down the
//!   site works as before and asks again later.
//! - **`payer_kind`**, per payment: `member`, `gift_from_you`, `own_test`, `free_month` or `gift`
//!   (made with Give a membership). A new field next to `kind`, which never changes.

use super::*;

const OWN_FILE: &str = "own-wallets.json";
const PAYERS_FILE: &str = "payers.json";
const MAX_OWN: usize = 20;
/// Lookups per round (one round a minute), so a site with a long history fills in gently.
const LOOKUPS_PER_ROUND: usize = 20;
/// A payment is looked up only once the public API has had time to see it.
const LOOKUP_AFTER_MS: i64 = 3 * 60 * 1000;

/// The creator's extra wallets, as saved.
pub fn own_list(home: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(home.join(OWN_FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Every owner hash that counts as the creator's: the creator wallet of each plan, the owner
/// record's owner and backup wallets, and the saved list.
pub fn own_hashes(s: &AppState) -> std::collections::HashSet<String> {
    let mut v: Vec<String> = s.levels.iter().map(|l| l.card.creator_address.clone()).collect();
    if let Some(r) = s.shop.as_ref().and_then(|sh| sh.record()) {
        v.push(r.owner);
        v.push(r.recovery);
    }
    v.extend(own_list(&s.home));
    v.iter().filter_map(|a| owner_hash_of(a).ok()).map(|h| h.to_string()).collect()
}

type PayerMap = std::collections::BTreeMap<String, Option<String>>;
static PAYERS: std::sync::Mutex<Option<(std::path::PathBuf, PayerMap)>> = std::sync::Mutex::new(None);

fn with_payers<T>(home: &std::path::Path, f: impl FnOnce(&mut PayerMap) -> T) -> T {
    let mut g = PAYERS.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_none_or(|(p, _)| p != home) {
        let m = std::fs::read_to_string(home.join(PAYERS_FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        *g = Some((home.to_path_buf(), m));
    }
    f(&mut g.as_mut().unwrap().1)
}

/// The payer read from a transaction's inputs, if it was looked up (`Some(None)`: looked up, none).
pub fn looked_up(home: &std::path::Path, txid: &str) -> Option<Option<String>> {
    with_payers(home, |m| m.get(txid).cloned())
}

fn save_payer(home: &std::path::Path, txid: &str, payer: Option<String>) {
    let m = with_payers(home, |m| {
        m.insert(txid.to_string(), payer);
        m.clone()
    });
    let _ = crate::prices::write_atomic(&home.join(PAYERS_FILE), serde_json::to_string(&m).unwrap_or_default().as_bytes());
}

/// The best known payer of a payment: from its inputs, else the change output's guess.
pub fn payer_of(home: &std::path::Path, e: &crate::indexer::Event) -> Option<String> {
    match looked_up(home, &e.txid) {
        Some(Some(a)) => Some(a),
        _ => e.payer.clone(),
    }
}

/// From the public API's answer for one transaction: the first input paid from a regular wallet
/// (contract coins, like the sales lane or the pass itself, are `p…` script addresses).
pub fn payer_from_api(v: &serde_json::Value) -> Option<String> {
    v["inputs"].as_array()?.iter().filter_map(|i| i["previous_outpoint_address"].as_str()).find(|a| owner_hash_of(a).is_ok()).map(String::from)
}

/// Payments worth a lookup: money in, paid by someone (auto-renewals are paid by the fees wallet;
/// trials cost nothing).
fn wants_lookup(e: &crate::indexer::Event) -> bool {
    e.amount_sompi > 0 && matches!(e.kind.as_str(), "monthly" | "lifetime" | "term" | "renew" | "upgrade")
}

fn api_base(network: &str) -> String {
    std::env::var("KASPASS_TX_API").unwrap_or_else(|_| if network == "mainnet" { "https://api.kaspa.org".into() } else { "https://api-tn10.kaspa.org".into() })
}

/// Background: looks up the payer of each payment once. Never blocks anything; if the API is
/// down, it tries again next round.
pub async fn run(s: AppState) {
    if std::env::var("KASPASS_TX_API").as_deref() == Ok("off") {
        return;
    }
    let base = api_base(&s.card.network);
    let http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).build().unwrap_or_default();
    let mut quiet_until = 0i64;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(if cfg!(test) { 1 } else { 60 })).await;
        if wall_ms() < quiet_until {
            continue;
        }
        let mut todo: Vec<String> = Vec::new();
        for l in s.levels.iter() {
            let snap = l.snap.read().await;
            for e in snap.events.iter().filter(|e| wants_lookup(e) && e.time_ms > 0 && wall_ms() - e.time_ms > LOOKUP_AFTER_MS) {
                if looked_up(&s.home, &e.txid).is_none() && !todo.contains(&e.txid) {
                    todo.push(e.txid.clone());
                }
            }
        }
        for txid in todo.into_iter().take(LOOKUPS_PER_ROUND) {
            let url = format!("{base}/transactions/{txid}?inputs=true&outputs=false&resolve_previous_outpoints=light");
            match http.get(&url).send().await {
                Ok(r) if r.status().is_success() => match r.json::<serde_json::Value>().await {
                    Ok(v) => save_payer(&s.home, &txid, payer_from_api(&v)),
                    Err(_) => break,
                },
                // Not known to the API: saved as unknown, never asked again.
                Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND => save_payer(&s.home, &txid, None),
                Ok(r) => {
                    eprintln!("payer lookups: {} answered {}; trying again in 10 minutes", base, r.status());
                    quiet_until = wall_ms() + 600_000;
                    break;
                }
                Err(e) => {
                    eprintln!("payer lookups: {base} can't be reached ({e}); trying again in 10 minutes");
                    quiet_until = wall_ms() + 600_000;
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }
}

/// What a payment is, by who paid and who got the pass.
pub fn kind_of(e: &crate::indexer::Event, payer: Option<&str>, own: &std::collections::HashSet<String>, keeper: Option<&str>, free: &std::collections::HashMap<String, &'static str>, notes: &std::collections::HashMap<String, crate::prices::PayNote>) -> &'static str {
    if notes.get(&e.txid).is_some_and(|n| n.kind == "gift") {
        return "gift";
    }
    // An auto-renewal is paid from the member's own prepaid balance; the fees wallet only pays its
    // network fee (and gets the change), so it is the member's payment.
    if e.kind == "autorenew" {
        return "member";
    }
    let sale = matches!(e.kind.as_str(), "monthly" | "lifetime" | "term");
    if free.contains_key(&e.txid) || (sale && payer.is_some() && payer == keeper) {
        return "free_month";
    }
    match payer.and_then(|a| owner_hash_of(a).ok()).map(|h| h.to_string()) {
        Some(h) if own.contains(&h) => {
            if h == e.owner_hash {
                "own_test"
            } else {
                "gift_from_you"
            }
        }
        _ => "member",
    }
}

/// Everything `kind_of` needs, read once per answer.
pub struct Ctx {
    pub own: std::collections::HashSet<String>,
    pub keeper: Option<String>,
    pub free: std::collections::HashMap<String, &'static str>,
    pub notes: std::collections::HashMap<String, crate::prices::PayNote>,
    pub home: std::path::PathBuf,
}

impl Ctx {
    pub fn new(s: &AppState) -> Self {
        Ctx { own: own_hashes(s), keeper: keeper_of(s), free: promo::free_txids(&s.home), notes: crate::prices::payments_log(&s.home), home: s.home.clone() }
    }
    pub fn payer(&self, e: &crate::indexer::Event) -> Option<String> {
        payer_of(&self.home, e)
    }
    pub fn kind(&self, e: &crate::indexer::Event) -> &'static str {
        let p = self.payer(e);
        kind_of(e, p.as_deref(), &self.own, self.keeper.as_deref(), &self.free, &self.notes)
    }
}

/// The creator's events with `payer` (the best known) and `payer_kind` added.
pub fn events_json(ctx: &Ctx, events: &[crate::indexer::Event]) -> Vec<serde_json::Value> {
    events
        .iter()
        .map(|e| {
            let mut v = serde_json::to_value(e).unwrap_or_default();
            v["payer"] = serde_json::json!(ctx.payer(e));
            v["payer_kind"] = serde_json::json!(ctx.kind(e));
            v
        })
        .collect()
}

/// Adds to each member row: when the pass started (its first purchase or trial in this plan),
/// that transaction, who paid for it and what that makes it.
pub fn add_to_passes(ctx: &Ctx, rows: &mut [serde_json::Value], events: &[crate::indexer::Event]) {
    for v in rows.iter_mut() {
        let owner = v["owner_hash"].as_str().unwrap_or_default().to_string();
        let first = events.iter().filter(|e| e.owner_hash == owner && matches!(e.kind.as_str(), "monthly" | "lifetime" | "term" | "trial" | "self_trial")).min_by_key(|e| (e.time_ms == 0, e.time_ms));
        match first {
            Some(e) => {
                v["start_ms"] = if e.time_ms > 0 { serde_json::json!(e.time_ms) } else { serde_json::Value::Null };
                v["purchase_txid"] = serde_json::json!(e.txid);
                let p = ctx.payer(e).or_else(|| v["bought_by"].as_str().map(String::from));
                v["payer"] = serde_json::json!(p);
                v["payer_kind"] = serde_json::json!(kind_of(e, p.as_deref(), &ctx.own, ctx.keeper.as_deref(), &ctx.free, &ctx.notes));
            }
            None => {
                // Bought before payments were kept: only the change output's guess.
                v["start_ms"] = serde_json::Value::Null;
                v["purchase_txid"] = serde_json::Value::Null;
                let p = v["bought_by"].as_str().map(String::from);
                v["payer"] = serde_json::json!(p);
                let kind = match p.as_deref().and_then(|a| owner_hash_of(a).ok()).map(|h| h.to_string()) {
                    _ if v["bought_by_keeper"].as_bool() == Some(true) => "free_month",
                    Some(h) if ctx.own.contains(&h) => {
                        if h == owner {
                            "own_test"
                        } else {
                            "gift_from_you"
                        }
                    }
                    _ => "member",
                };
                v["payer_kind"] = serde_json::json!(kind);
            }
        }
    }
}

#[derive(Deserialize)]
pub struct OwnRequest {
    session: String,
    /// "add" or "remove".
    action: String,
    address: String,
}

fn own_view(s: &AppState) -> serde_json::Value {
    let record = s.shop.as_ref().and_then(|sh| sh.record());
    serde_json::json!({
        "creator": record.as_ref().map(|r| r.owner.clone()).unwrap_or_else(|| s.card.creator_address.clone()),
        "backup": record.map(|r| r.recovery),
        "added": own_list(&s.home),
    })
}

/// `GET /v1/creator/own-wallets?session=`: the creator and backup wallets, and the ones added.
pub async fn creator_get(State(s): State<AppState>, Query(q): Query<SessionQuery>) -> Result<Json<serde_json::Value>, ApiError> {
    creator_of(&s, &q.session)?;
    Ok(Json(own_view(&s)))
}

/// `POST /v1/creator/own-wallets {session, action, address}`: add or remove one of your own
/// wallets. An address on this site's network, or a .kas or .k name that resolves to one.
pub async fn creator_set(State(s): State<AppState>, Json(req): Json<OwnRequest>) -> Result<Json<serde_json::Value>, ApiError> {
    creator_of(&s, &req.session)?;
    let mut list = own_list(&s.home);
    match req.action.as_str() {
        "remove" => list.retain(|a| a != req.address.trim()),
        "add" => {
            let input = req.address.trim();
            if input.is_empty() {
                return Err(bad("paste a wallet address, or a .kas or .k name"));
            }
            let (addr, _) = resolve_recipient(&s, input).await?;
            let want = if expected_prefix(&s.card.network) == kaspa_addresses::Prefix::Mainnet { "kaspa:" } else { "kaspatest:" };
            if !addr.starts_with(want) {
                return Err(bad(&format!("that address is for another network; this site uses {want} addresses")));
            }
            owner_hash_of(&addr).map_err(|_| bad("only regular wallet addresses can be added (not contract addresses)"))?;
            if !list.contains(&addr) {
                if list.len() >= MAX_OWN {
                    return Err(bad(&format!("at most {MAX_OWN} wallets")));
                }
                list.push(addr);
            }
        }
        _ => return Err(bad("action must be add or remove")),
    }
    crate::prices::write_atomic(&s.home.join(OWN_FILE), serde_json::to_string_pretty(&list).unwrap_or_default().as_bytes()).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(own_view(&s)))
}

#[derive(Deserialize)]
pub struct WhoRequest {
    session: String,
    owner_hash: String,
    address: String,
}

/// `POST /v1/creator/member-wallet {session, owner_hash, address}`: "Who is this?" on a member
/// row. Saved only if the address is the member's own (it hashes to the pass's owner); kept on
/// this server for the creator only.
pub async fn creator_who(State(s): State<AppState>, Json(req): Json<WhoRequest>) -> Result<Json<serde_json::Value>, ApiError> {
    creator_of(&s, &req.session)?;
    let h = req.owner_hash.trim().to_lowercase();
    let mut known = false;
    for l in s.levels.iter() {
        if l.snap.read().await.passes.iter().any(|p| p.owner_hash == h) {
            known = true;
            break;
        }
    }
    if !known {
        return Err(bad("that isn't a member of this site"));
    }
    let (addr, _) = resolve_recipient(&s, req.address.trim()).await?;
    let got = owner_hash_of(&addr).map_err(|_| bad("that isn't a regular wallet address"))?.to_string();
    if got != h {
        return Err(bad("that wallet doesn't hold this membership"));
    }
    members::remember(&s.home, &addr);
    Ok(Json(serde_json::json!({ "ok": true, "owner_address": members::address_of(&s.home, &h).unwrap_or(addr) })))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "kaspatest:qq789twmfl0sntu57ry56llf9gux5lnse79pmpv3vwrtkff4c7cmzy2gvg8je";

    fn ev(kind: &str, owner: &str, txid: &str) -> crate::indexer::Event {
        crate::indexer::Event { txid: txid.into(), kind: kind.into(), owner_hash: owner.into(), amount_sompi: 100, fee_sompi: 0, creator_sompi: 100, voucher: false, time_ms: 1, payer: None }
    }

    #[test]
    fn payer_comes_from_the_inputs_not_the_contracts() {
        let v = serde_json::json!({ "inputs": [
            { "previous_outpoint_address": "kaspa:pp5hlwpa56xw8yz0q3hn8xq8yq7yqjv6yfd3q3f4gvr0f3aj4gqzk9w8nm" },
            { "previous_outpoint_address": "kaspatest:qq789twmfl0sntu57ry56llf9gux5lnse79pmpv3vwrtkff4c7cmzy2gvg8je" }
        ]});
        assert_eq!(payer_from_api(&v).as_deref(), Some(ME));
        assert_eq!(payer_from_api(&serde_json::json!({ "inputs": [] })), None);
    }

    #[test]
    fn labels_follow_who_paid_and_who_got_it() {
        let me = owner_hash_of(ME).unwrap().to_string();
        let other = "ab".repeat(32);
        let own: std::collections::HashSet<String> = [me.clone()].into();
        let free: std::collections::HashMap<String, &'static str> = [("f".to_string(), "promotion")].into();
        let mut notes = std::collections::HashMap::new();
        notes.insert("g".to_string(), crate::prices::PayNote { currency: "CAD".into(), amount: 1.0, credit: 0.0, kind: "gift".into() });
        let k = |e: &crate::indexer::Event, p: Option<&str>| kind_of(e, p, &own, Some("kaspatest:keeper"), &free, &notes);
        assert_eq!(k(&ev("monthly", &other, "a"), Some(ME)), "gift_from_you");
        assert_eq!(k(&ev("monthly", &me, "a"), Some(ME)), "own_test");
        assert_eq!(k(&ev("monthly", &other, "f"), Some(ME)), "free_month");
        assert_eq!(k(&ev("monthly", &other, "a"), Some("kaspatest:keeper")), "free_month");
        assert_eq!(k(&ev("monthly", &other, "g"), Some(ME)), "gift");
        assert_eq!(k(&ev("monthly", &other, "a"), None), "member");
        assert_eq!(k(&ev("autorenew", &other, "a"), Some("kaspatest:keeper")), "member", "an auto-renewal is the member's prepaid KAS");
        assert_eq!(k(&ev("renew", &other, "a"), Some(ME)), "gift_from_you");
        assert_eq!(k(&ev("monthly", &other, "a"), Some("kaspatest:qpevq5sqlafvh8vxf5hcuk3d76gd7yyunu5vch53fpec8d5lmglmsn8xdrekj")), "member");
    }

    #[test]
    fn member_rows_get_their_start_their_purchase_and_who_paid() {
        let dir = std::env::temp_dir().join(format!("kp-payers-rows-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let me = owner_hash_of(ME).unwrap().to_string();
        let other = "ab".repeat(32);
        let ctx = Ctx { own: [me.clone()].into(), keeper: None, free: Default::default(), notes: Default::default(), home: dir.clone() };
        let mut buy = ev("monthly", &other, "buy1");
        buy.time_ms = 1_764_000_000_000;
        buy.payer = Some(ME.into());
        let mut renew = ev("renew", &other, "renew1");
        renew.time_ms = 1_766_000_000_000;
        let mut rows = vec![serde_json::json!({ "owner_hash": other, "bought_by": null }), serde_json::json!({ "owner_hash": "cd".repeat(32), "bought_by": ME })];
        add_to_passes(&ctx, &mut rows, &[renew, buy]);
        assert_eq!(rows[0]["start_ms"], 1_764_000_000_000i64);
        assert_eq!(rows[0]["purchase_txid"], "buy1");
        assert_eq!(rows[0]["payer_kind"], "gift_from_you");
        // Bought before payments were kept: no start, the change guess for who paid.
        assert!(rows[1]["start_ms"].is_null());
        assert_eq!(rows[1]["payer_kind"], "gift_from_you");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_looked_up_payer_wins_over_the_change_guess_and_is_kept() {
        let dir = std::env::temp_dir().join(format!("kp-payers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut e = ev("monthly", "x", "t1");
        e.payer = Some("kaspatest:guess".into());
        assert_eq!(payer_of(&dir, &e).as_deref(), Some("kaspatest:guess"));
        save_payer(&dir, "t1", Some(ME.into()));
        assert_eq!(payer_of(&dir, &e).as_deref(), Some(ME));
        // Looked up with no answer: the guess stays, and it isn't asked again.
        save_payer(&dir, "t2", None);
        assert_eq!(looked_up(&dir, "t2"), Some(None));
        assert!(std::fs::read_to_string(dir.join(PAYERS_FILE)).unwrap().contains("t1"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
