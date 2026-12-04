//! Anonymous daily counts (update 106): how many visitors opened the membership page, arrived
//! from a partner's `return=` link, pressed a plan's button, signed in, and started, finished,
//! failed or cancelled a payment, per day in the site's zone.
//!
//! Nothing about anyone is kept. No cookies, no wallet addresses, no IP addresses saved. The page
//! sends one small beacon per event (`POST /v1/count {event}`). So that one person can't count a
//! thousand times, the server keeps, in memory only, a set of `sha256(daily secret, IP, event)`;
//! the secret is new each day and the set is thrown away with it. So each number is "visitors who
//! did this today", counted at most once per visitor per day, and approximate (a phone moving
//! between networks counts twice; a household behind one address counts once).
//!
//! The creator reads them in the dashboard (`/v1/creator/counts`, and a CSV). A read-only
//! `GET /v1/counts` answers only while the creator has turned it on in Settings
//! (`counts-public.json`, off by default); otherwise it is a 404. Counting starts when 106 is
//! installed: there is no history before it.

use super::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};

/// The events, in the order of the CSV's columns and the endpoint's fields (KasTax reply 98).
/// These names are public API for partners: never rename or remove one.
pub const EVENTS: [&str; 8] = ["page_opens", "return_arrivals", "plan_presses", "signins", "pay_started", "pay_finished", "pay_failed", "pay_cancelled"];
/// The shape's version in `GET /v1/counts`.
pub const VERSION: u32 = 1;
const FILE: &str = "counts.json";
const SWITCH_FILE: &str = "counts-public.json";
/// Days kept (a little over a year).
const MAX_DAYS: usize = 400;
/// Visitors remembered per day before counting stops for the rest of the day (memory bound).
const MAX_SEEN: usize = 200_000;
/// Most days one read can ask for.
const MAX_READ_DAYS: usize = 400;

#[derive(Default, Serialize, Deserialize, Clone, PartialEq, Debug)]
struct Stored {
    /// The first day anything was counted (yyyy-mm-dd in the zone of that day).
    #[serde(default)]
    since: Option<String>,
    /// Day -> event -> count.
    #[serde(default)]
    days: BTreeMap<String, BTreeMap<String, u64>>,
}

struct Counter {
    stored: Stored,
    dirty: bool,
    /// The day the secret and the seen set belong to.
    day: String,
    secret: [u8; 32],
    seen: HashSet<[u8; 16]>,
}

static COUNTERS: std::sync::OnceLock<Mutex<HashMap<std::path::PathBuf, Counter>>> = std::sync::OnceLock::new();

fn counters() -> std::sync::MutexGuard<'static, HashMap<std::path::PathBuf, Counter>> {
    COUNTERS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn load(home: &std::path::Path) -> Stored {
    std::fs::read_to_string(home.join(FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn with<R>(home: &std::path::Path, f: impl FnOnce(&mut Counter) -> R) -> R {
    let mut m = counters();
    let c = m.entry(home.to_path_buf()).or_insert_with(|| Counter { stored: load(home), dirty: false, day: String::new(), secret: [0; 32], seen: HashSet::new() });
    f(c)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The site's zone for counting: the early price's or the promotion's, else UTC (`tz_min` 0).
pub(crate) fn zone(home: &std::path::Path) -> (i32, Option<String>) {
    cardspec::site_zone(home).unwrap_or((0, None))
}

/// yyyy-mm-dd of `ms` in a zone `tz_min` minutes east of UTC.
fn day_of(ms: i64, tz_min: i32) -> String {
    utc_iso(ms + tz_min as i64 * 60_000)[..10].to_string()
}

/// Counts one event. `ip` is the visitor's address as the guard sees it (None from tools on the
/// server itself, which aren't de-duplicated). Returns whether it was counted.
fn record(c: &mut Counter, event: &str, ip: Option<&str>, now: i64, tz_min: i32) -> bool {
    let day = day_of(now, tz_min);
    if day != c.day {
        c.day = day.clone();
        c.secret = secp256k1::rand::random();
        c.seen.clear();
    }
    if let Some(ip) = ip {
        if c.seen.len() >= MAX_SEEN {
            return false;
        }
        let mut h = Sha256::new();
        h.update(c.secret);
        h.update(ip.as_bytes());
        h.update([0]);
        h.update(event.as_bytes());
        let d = h.finalize();
        let mut k = [0u8; 16];
        k.copy_from_slice(&d[..16]);
        if !c.seen.insert(k) {
            return false;
        }
    }
    if c.stored.since.as_deref().map_or(true, |s| day.as_str() < s) {
        c.stored.since = Some(day.clone());
    }
    *c.stored.days.entry(day).or_default().entry(event.to_string()).or_default() += 1;
    while c.stored.days.len() > MAX_DAYS {
        let first = c.stored.days.keys().next().cloned();
        if let Some(f) = first {
            c.stored.days.remove(&f);
        }
    }
    c.dirty = true;
    true
}

/// One day's row, its fields in the order KasTax asked for (reply 98). Structs keep their order
/// when serialized; a `json!` map would sort the keys.
#[derive(Serialize)]
pub struct Row {
    date: String,
    page_opens: u64,
    return_arrivals: u64,
    plan_presses: u64,
    signins: u64,
    pay_started: u64,
    pay_finished: u64,
    pay_failed: u64,
    pay_cancelled: u64,
}

/// The answer of `GET /v1/counts` (and the creator's, with `public`), in this order.
#[derive(Serialize)]
pub struct Answer {
    version: u32,
    tz_min: i32,
    zone: Option<String>,
    read_ms: i64,
    counting_since: Option<String>,
    events: [&'static str; 8],
    days: Vec<Row>,
    #[serde(skip_serializing_if = "Option::is_none")]
    public: Option<bool>,
}

/// One row per day, oldest first, from `days` days ago through today, every day present with
/// zeros on a quiet one; days before counting started are left out (a missing day means "not
/// counted").
fn rows(st: &Stored, now: i64, tz_min: i32, days: usize) -> Vec<Row> {
    let mut out = Vec::new();
    let Some(since) = st.since.as_deref() else { return out };
    for i in 0..days.clamp(1, MAX_READ_DAYS) {
        let d = day_of(now - i as i64 * 86_400_000, tz_min);
        if d.as_str() < since {
            break;
        }
        let m = st.days.get(&d);
        let n = |e: &str| m.and_then(|m| m.get(e)).copied().unwrap_or(0);
        out.push(Row {
            page_opens: n("page_opens"),
            return_arrivals: n("return_arrivals"),
            plan_presses: n("plan_presses"),
            signins: n("signins"),
            pay_started: n("pay_started"),
            pay_finished: n("pay_finished"),
            pay_failed: n("pay_failed"),
            pay_cancelled: n("pay_cancelled"),
            date: d,
        });
    }
    out.reverse();
    out
}

fn answer(home: &std::path::Path, days: usize) -> Answer {
    let (tz_min, zone) = zone(home);
    let now = now_ms();
    let st = with(home, |c| c.stored.clone());
    Answer { version: VERSION, tz_min, zone, read_ms: now, counting_since: st.since.clone(), events: EVENTS, days: rows(&st, now, tz_min, days), public: None }
}

/// Whether the creator has made `GET /v1/counts` public (Settings › General). Off by default.
pub fn is_public(home: &std::path::Path) -> bool {
    std::fs::read_to_string(home.join(SWITCH_FILE)).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v["public"].as_bool()).unwrap_or(false)
}

/// Writes the counts every 30 s when something changed (so a restart loses at most that much).
pub async fn run(home: std::path::PathBuf) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        flush(&home);
    }
}

fn flush(home: &std::path::Path) {
    let text = with(home, |c| {
        if !c.dirty {
            return None;
        }
        c.dirty = false;
        serde_json::to_string(&c.stored).ok()
    });
    if let Some(t) = text {
        let tmp = home.join("counts.json.tmp");
        if std::fs::write(&tmp, t).is_ok() {
            let _ = std::fs::rename(tmp, home.join(FILE));
        }
    }
}

#[derive(Deserialize)]
struct Beacon {
    event: String,
}

/// `POST /v1/count {event}` (sent with `navigator.sendBeacon`, so as text): 204 when taken.
/// Only from this site's own pages (the guard refuses other origins); its own rate limit.
pub async fn beacon(State(s): State<AppState>, headers: HeaderMap, body: String) -> StatusCode {
    if body.len() > 200 {
        return StatusCode::PAYLOAD_TOO_LARGE;
    }
    let Ok(b) = serde_json::from_str::<Beacon>(&body) else { return StatusCode::BAD_REQUEST };
    let Some(event) = EVENTS.iter().find(|e| **e == b.event) else { return StatusCode::BAD_REQUEST };
    let (tz_min, _) = zone(&s.home);
    let ip = client_ip(&headers);
    with(&s.home, |c| record(c, event, ip.as_deref(), now_ms(), tz_min));
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
pub struct DaysQ {
    #[serde(default)]
    days: Option<usize>,
}

/// `GET /v1/counts?days=30`: the daily totals, only while the creator has turned it on;
/// otherwise 404. One row per day (see `rows`), never anything about a visitor.
pub async fn public(State(s): State<AppState>, Query(q): Query<DaysQ>) -> Result<Json<Answer>, ApiError> {
    if !is_public(&s.home) {
        return Err((StatusCode::NOT_FOUND, "this site's daily counts aren't public (the creator can turn them on in the dashboard's Settings)".into()));
    }
    Ok(Json(answer(&s.home, q.days.unwrap_or(30))))
}

#[derive(Deserialize)]
pub struct CreatorQ {
    session: String,
    #[serde(default)]
    days: Option<usize>,
}

/// `GET /v1/creator/counts?session=&days=30`: the same, for the creator, with the switch.
pub async fn creator_get(State(s): State<AppState>, Query(q): Query<CreatorQ>) -> Result<Json<Answer>, ApiError> {
    creator_of(&s, &q.session)?;
    let mut v = answer(&s.home, q.days.unwrap_or(30));
    v.public = Some(is_public(&s.home));
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct SetRequest {
    session: String,
    public: bool,
}

/// `POST /v1/creator/counts {session, public}`: turns the read-only `GET /v1/counts` on or off.
pub async fn creator_set(State(s): State<AppState>, Json(req): Json<SetRequest>) -> Result<Json<serde_json::Value>, ApiError> {
    creator_of(&s, &req.session)?;
    std::fs::write(s.home.join(SWITCH_FILE), serde_json::json!({ "public": req.public }).to_string()).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true, "public": req.public })))
}

/// `GET /v1/creator/counts.csv?session=`: every counted day as CSV (date, then one column per
/// event).
pub async fn creator_csv(State(s): State<AppState>, Query(q): Query<CreatorQ>) -> Result<axum::response::Response, ApiError> {
    creator_of(&s, &q.session)?;
    let v = serde_json::to_value(answer(&s.home, q.days.unwrap_or(MAX_READ_DAYS))).unwrap_or_default();
    Ok(csv_response("kaspass-daily-counts.csv", &csv_of(&v)))
}

fn csv_of(v: &serde_json::Value) -> String {
    let mut body = format!("date,{}\n", EVENTS.join(","));
    for r in v["days"].as_array().into_iter().flatten() {
        body.push_str(r["date"].as_str().unwrap_or(""));
        for e in EVENTS {
            body.push_str(&format!(",{}", r[e].as_u64().unwrap_or(0)));
        }
        body.push('\n');
    }
    body
}

fn csv_response(file: &str, body: &str) -> axum::response::Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{file}\"")),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        body.to_string(),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Counter {
        Counter { stored: Stored::default(), dirty: false, day: String::new(), secret: [0; 32], seen: HashSet::new() }
    }

    // Dec 4, 2026, 12:00 UTC.
    const NOON: i64 = 1_796_385_600_000;

    #[test]
    fn one_visitor_counts_once_per_event_per_day() {
        let mut c = fresh();
        assert!(record(&mut c, "page_opens", Some("203.0.113.1"), NOON, -420));
        assert!(!record(&mut c, "page_opens", Some("203.0.113.1"), NOON + 1000, -420));
        assert!(record(&mut c, "plan_presses", Some("203.0.113.1"), NOON, -420));
        assert!(record(&mut c, "page_opens", Some("203.0.113.2"), NOON, -420));
        assert_eq!(c.stored.days["2026-12-04"]["page_opens"], 2);
        // The next day the same visitor counts again (a new secret, the set thrown away).
        let secret = c.secret;
        assert!(record(&mut c, "page_opens", Some("203.0.113.1"), NOON + 86_400_000, -420));
        assert_ne!(secret, c.secret);
        assert_eq!(c.seen.len(), 1);
    }

    #[test]
    fn keeps_no_address() {
        let mut c = fresh();
        record(&mut c, "signins", Some("203.0.113.9"), NOON, -420);
        let text = serde_json::to_string(&c.stored).unwrap();
        assert!(!text.contains("203.0.113.9") && !text.contains("203"), "{text}");
        assert_eq!(text, r#"{"since":"2026-12-04","days":{"2026-12-04":{"signins":1}}}"#);
    }

    #[test]
    fn days_follow_the_sites_zone() {
        let mut c = fresh();
        // Dec 5, 03:00 UTC is still Dec 4 in Vancouver (UTC-7).
        record(&mut c, "page_opens", None, NOON + 15 * 3_600_000, -420);
        assert!(c.stored.days.contains_key("2026-12-04"));
        record(&mut c, "page_opens", None, NOON + 15 * 3_600_000, 0);
        assert!(c.stored.days.contains_key("2026-12-05"));
    }

    #[test]
    fn rows_have_every_day_since_counting_started_with_zeros() {
        let mut c = fresh();
        record(&mut c, "page_opens", None, NOON, -420);
        record(&mut c, "pay_finished", None, NOON + 2 * 86_400_000, -420);
        let r = rows(&c.stored, NOON + 2 * 86_400_000, -420, 30);
        let dates: Vec<&str> = r.iter().map(|x| x.date.as_str()).collect();
        assert_eq!(dates, ["2026-12-04", "2026-12-05", "2026-12-06"]);
        assert_eq!(r[1].page_opens, 0);
        assert_eq!(r[2].pay_finished, 1);
        // The fields in the agreed order (KasTax reply 98): date, then EVENTS.
        let text = serde_json::to_string(&r[0]).unwrap();
        let mut at = 0;
        for f in std::iter::once("date").chain(EVENTS) {
            let i = text.find(&format!("\"{f}\"")).unwrap_or_else(|| panic!("{f} missing: {text}"));
            assert!(i >= at, "{f} out of order: {text}");
            at = i;
        }
        // Asking for one day gives today only.
        assert_eq!(rows(&c.stored, NOON + 2 * 86_400_000, -420, 1).len(), 1);
        assert!(rows(&Stored::default(), NOON, -420, 30).is_empty());
    }

    #[test]
    fn answer_fields_keep_their_order() {
        let a = Answer { version: VERSION, tz_min: -420, zone: Some("America/Vancouver".into()), read_ms: 1, counting_since: None, events: EVENTS, days: vec![], public: None };
        let text = serde_json::to_string(&a).unwrap();
        assert_eq!(text, r#"{"version":1,"tz_min":-420,"zone":"America/Vancouver","read_ms":1,"counting_since":null,"events":["page_opens","return_arrivals","plan_presses","signins","pay_started","pay_finished","pay_failed","pay_cancelled"],"days":[]}"#);
    }

    #[test]
    fn event_names_are_fixed() {
        // Public API for partners (KasTax reply 98): a rename must fail here first.
        assert_eq!(EVENTS, ["page_opens", "return_arrivals", "plan_presses", "signins", "pay_started", "pay_finished", "pay_failed", "pay_cancelled"]);
    }

    #[test]
    fn public_switch_is_off_by_default_and_csv_has_every_column() {
        let dir = std::env::temp_dir().join(format!("kp-counts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_public(&dir));
        std::fs::write(dir.join(SWITCH_FILE), r#"{"public":true}"#).unwrap();
        assert!(is_public(&dir));
        let v = serde_json::json!({ "days": [{ "date": "2026-12-04", "page_opens": 3, "pay_finished": 1 }] });
        assert_eq!(csv_of(&v), "date,page_opens,return_arrivals,plan_presses,signins,pay_started,pay_finished,pay_failed,pay_cancelled\n2026-12-04,3,0,0,0,0,1,0,0\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
