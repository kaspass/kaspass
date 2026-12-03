//! `card_spec` in `/v1/page` (update 104): the shared price card, described for other sites.
//!
//! Kaspa Vision's homepage draws the same plan cards as pass.kaspa.vision (their reply 94, direction
//! C, picked by the owner on Dec 2, 2026). This object tells it how our "kaspa-vision" card style
//! looks, so their page can follow ours by itself and their tests can catch a change the day it
//! ships. It is present only when the site's card style is "kaspa-vision", and absent otherwise (a
//! reader keeps the last version it knew, as for a raised version).
//!
//! Everything here comes from the same values `web/cards.css` uses (its `--kv-*` variables); the
//! unit test at the bottom fails when the two disagree, so they can't drift apart.
//!
//! **The version rule** (agreed with Kaspa Vision, their reply 94, our reply 104):
//! - **Keeps the version:** a colour, a size, a weight, a badge tone's colours, the button's words,
//!   the date zone, `css_sha256`. A reader takes these by itself after checking each value.
//! - **Raises the version:** a line added or removed, a different order, a new kind of part (a new
//!   badge kind, a new state, a second button), a new field a reader would have to understand, a
//!   different font, a different mark file. A reader keeps the last look it knows until it catches up.
//! - Raising it also means a line in our next reply to Kaspa Vision (START-HERE, "Card changes").

use std::sync::LazyLock;

/// See the version rule above.
pub(crate) const VERSION: u32 = 1;
/// The card style this describes.
pub(crate) const STYLE: &str = "kaspa-vision";

/// The card's lines, top to bottom (spec section 1); a site leaves out lines it has nothing for.
const ORDER: [&str; 13] = ["chosen_tag", "name", "about", "badges", "amount", "set_at", "viewer_currency", "early_note", "offer", "includes", "perks", "note", "button"];

/// The colour names, and their values at night and by day (cards.css `--kv-<name>`, `_` as `-`).
const COLOR_NAMES: [&str; 16] = ["bg", "card", "inset", "soft", "line", "line2", "ink", "ink2", "muted", "accent", "accent_ink", "warm", "warm_ink", "save_fill", "save_ink", "check"];
const NIGHT: [&str; 16] = ["#081013", "#0F1F23", "#081013", "#16292D", "#1C3135", "#2E4A47", "#E6F2EF", "#B9CFCA", "#9DB8B2", "#49EACB", "#05211C", "#F2A65A", "#0F1F23", "#17383A", "#49EACB", "#4CC27E"];
const DAY: [&str; 16] = ["#F4F9F7", "#FFFFFF", "#F4F9F7", "#E0ECE8", "#D3E3DE", "#AFC9C2", "#0B2420", "#2F4D48", "#4A6863", "#137F6D", "#FFFFFF", "#B35A0E", "#FFFFFF", "#D9EAE6", "#0F6B5C", "#17753F"];

/// Sizes in CSS pixels (cards.css `--kv-size-<name>`).
const SIZES: [(&str, f64); 20] = [
    ("pad", 24.0),
    ("pad_narrow", 20.0),
    ("radius", 18.0),
    ("gap", 10.0),
    ("name", 20.0),
    ("about", 14.5),
    ("badge", 11.0),
    ("amount", 36.0),
    ("unit", 16.0),
    ("per", 14.0),
    ("set_at", 13.5),
    ("note", 13.5),
    ("includes", 14.0),
    ("perk", 14.5),
    ("perk_gap", 8.0),
    ("button_h", 48.0),
    ("button", 15.0),
    ("highlight", 2.0),
    ("offer_radius", 14.0),
    ("offer_pad", 16.0),
];
/// Font weights (cards.css `--kv-w-<name>`).
const WEIGHTS: [(&str, u32); 6] = [("name", 700), ("amount", 700), ("unit", 700), ("includes", 600), ("badge", 600), ("button", 600)];
/// The Kaspa mark beside a KAS amount: its size and the clear space before the number (cards.css
/// `--kv-size-mark`, `--kv-size-mark-gap`). The kit asks for a quarter of the icon's size.
const MARK_SIZE: f64 = 28.0;
const MARK_GAP: f64 = 8.0;
const MARK_DARK: &[u8] = include_bytes!("../../web/kaspa-mark-on-dark.svg");
const MARK_LIGHT: &[u8] = include_bytes!("../../web/kaspa-mark-on-light.svg");
/// The served `/assets/cards.css` (the same bytes `ASSETS` serves).
const CARDS_CSS: &[u8] = include_bytes!("../../web/cards.css");

const FONT_HEAD: &str = "Bricolage Grotesque";
const FONT_BODY: &str = "IBM Plex Sans";
/// The creator's own badge tones that look the same by day and at night: (tone, fill, words).
const FIXED_TONES: [(&str, &str, &str); 5] = [("gold", "#F2C86B", "#2A1D00"), ("green", "#3CCF7E", "#04220F"), ("red", "#C9302C", "#FFFFFF"), ("purple", "#6D4CF0", "#FFFFFF"), ("grey", "#56615F", "#FFFFFF")];
/// How the early price and the offer's end are written, for every visitor ("Dec 31, 2026").
pub(crate) const DATE_FORMAT: &str = "MMM d, yyyy";

/// A size as JSON: whole ones as integers (24, not 24.0), as Kaspa Vision's fixture writes them.
fn px(v: f64) -> serde_json::Value {
    if v.fract() == 0.0 { serde_json::json!(v as i64) } else { serde_json::json!(v) }
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::Digest;
    faster_hex::hex_string(&sha2::Sha256::digest(b))
}

fn color(night: bool, name: &str) -> &'static str {
    let i = COLOR_NAMES.iter().position(|n| *n == name).expect("a colour name");
    if night { NIGHT[i] } else { DAY[i] }
}

/// The parts that don't depend on the site.
static FIXED: LazyLock<serde_json::Value> = LazyLock::new(|| {
    let colors = |look: &[&str; 16]| serde_json::Value::Object(COLOR_NAMES.iter().zip(look.iter()).map(|(n, v)| (n.to_string(), serde_json::json!(v))).collect());
    let pair = |name: &str, ink: &str| serde_json::json!({ "night": [color(true, name), color(true, ink)], "day": [color(false, name), color(false, ink)] });
    let mut tones = serde_json::Map::new();
    tones.insert("warm".into(), pair("warm", "warm_ink"));
    // In this style the accent tone is the soft bubble, for every badge in it (the automatic saving,
    // and any of the creator's own): colors.save_fill and colors.save_ink, with a 1 px inner line of
    // the accent at 45% (Kaspa Vision's check, their reply 95, allows only night, day and soft).
    let mut accent = pair("save_fill", "save_ink");
    accent["soft"] = serde_json::json!(true);
    tones.insert("accent".into(), accent);
    for (t, fill, ink) in FIXED_TONES {
        tones.insert(t.into(), serde_json::json!({ "night": [fill, ink], "day": [fill, ink] }));
    }
    serde_json::json!({
        "version": VERSION,
        "style": STYLE,
        "css_sha256": sha256_hex(CARDS_CSS),
        "order": ORDER,
        "colors": { "night": colors(&NIGHT), "day": colors(&DAY) },
        "fonts": { "head": FONT_HEAD, "body": FONT_BODY },
        "sizes": serde_json::Value::Object(SIZES.iter().map(|(n, v)| (n.to_string(), px(*v))).collect()),
        "weights": serde_json::Value::Object(WEIGHTS.iter().map(|(n, v)| (n.to_string(), serde_json::json!(v))).collect()),
        "mark": {
            "file": "/assets/kaspa-mark-on-dark.svg",
            "file_day": "/assets/kaspa-mark-on-light.svg",
            "sha256": sha256_hex(MARK_DARK),
            "sha256_day": sha256_hex(MARK_LIGHT),
            "size": px(MARK_SIZE),
            "gap": px(MARK_GAP),
        },
        "perk_marks": "check",
        "badge_tones": tones,
    })
});

/// The site's time zone for its dates, as `(tz_min, zone)` (`zone` is None when the date was saved
/// before update 104; never guessed): the newest early price saved with its
/// offset, else the running promotion's (its own, or the fallback in `promo::zone_for`). None when
/// the site has neither.
pub(crate) fn site_zone(home: &std::path::Path) -> Option<(i32, Option<String>)> {
    let early = crate::prices::level_prices(home).into_values().filter_map(|lp| lp.founding).filter(|f| f.tz_min.is_some_and(|m| (-720..=840).contains(&m))).max_by_key(|f| f.until_ms);
    if let Some(f) = early {
        return Some((f.tz_min.unwrap_or_default(), f.zone));
    }
    super::promo::read_promo(home).map(|p| super::promo::zone_for(home, &p))
}

/// `card_spec` for `/v1/page`, or None when the site's card style isn't "kaspa-vision".
/// `level_word` is the site's word for a plan ("plan" on pass.kaspa.vision).
pub(crate) fn card_spec(style: &str, level_word: &str, home: &std::path::Path) -> Option<serde_json::Value> {
    if style != STYLE {
        return None;
    }
    let mut v = FIXED.clone();
    // The highlighted plan's button is filled; `others` says how the rest look.
    v["button"] = serde_json::json!({ "words": format!("Choose this {level_word}"), "name": "Choose {plan}", "others": "outline" });
    let (tz_min, zone) = site_zone(home).map_or((serde_json::Value::Null, serde_json::Value::Null), |(m, z)| (serde_json::json!(m), serde_json::json!(z)));
    v["dates"] = serde_json::json!({ "zone": zone, "tz_min": tz_min, "format": DATE_FORMAT });
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `--kv-*` variables of one cards.css block (the first block whose selector is `sel`).
    fn vars(css: &str, sel: &str) -> Vec<(String, String)> {
        let start = css.find(&format!("{sel} {{")).unwrap_or_else(|| panic!("{sel} not in cards.css")) + sel.len() + 2;
        let body = &css[start..start + css[start..].find('}').unwrap()];
        let body: String = body.split("/*").map(|p| p.split_once("*/").map_or(p, |(_, rest)| rest)).collect();
        body.split(';')
            .filter_map(|d| d.trim().strip_prefix("--kv-").and_then(|d| d.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
            .collect()
    }

    #[test]
    fn card_spec_matches_cards_css() {
        let css = String::from_utf8(CARDS_CSS.to_vec()).unwrap();
        let night = vars(&css, r#":root[data-cards="kaspa-vision"]"#);
        let day = vars(&css, r#":root[data-cards="kaspa-vision"][data-theme="light"]"#);
        let get = |vs: &[(String, String)], k: &str| vs.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_else(|| panic!("--kv-{k} missing in cards.css"));
        // Every colour, both looks.
        for (i, n) in COLOR_NAMES.iter().enumerate() {
            let k = n.replace('_', "-");
            assert_eq!(get(&night, &k).to_uppercase(), NIGHT[i], "night {n}");
            assert_eq!(get(&day, &k).to_uppercase(), DAY[i], "day {n}");
        }
        // Every size and weight, and the mark.
        for (n, v) in SIZES {
            assert_eq!(get(&night, &format!("size-{}", n.replace('_', "-"))), format!("{v}px"), "size {n}");
        }
        for (n, v) in WEIGHTS {
            assert_eq!(get(&night, &format!("w-{}", n.replace('_', "-"))), v.to_string(), "weight {n}");
        }
        assert_eq!(get(&night, "size-mark"), format!("{MARK_SIZE}px"));
        assert_eq!(get(&night, "size-mark-gap"), format!("{MARK_GAP}px"));
        // Nothing in cards.css that the spec doesn't say.
        let known: Vec<String> = COLOR_NAMES.iter().map(|n| n.replace('_', "-")).chain(SIZES.iter().map(|(n, _)| format!("size-{}", n.replace('_', "-")))).chain(WEIGHTS.iter().map(|(n, _)| format!("w-{}", n.replace('_', "-")))).chain(["size-mark".to_string(), "size-mark-gap".to_string()]).collect();
        for (k, _) in night.iter().chain(day.iter()) {
            assert!(known.contains(k), "--kv-{k} in cards.css but not in card_spec");
        }
        // The day block only changes colours.
        assert_eq!(day.len(), COLOR_NAMES.len());
        // The fonts, the creator's fixed tones and the mark files.
        assert!(css.contains(&format!("--font-head: '{FONT_HEAD}'")) && css.contains(&format!("--font-body: '{FONT_BODY}'")));
        for (t, fill, ink) in FIXED_TONES {
            assert!(css.contains(&format!(".cs-badge.t-{t} {{ background: {fill}; color: {ink}; }}")), "tone {t}");
        }
        assert!(css.contains(r#"--kp-mark: url("/assets/kaspa-mark-on-dark.svg");"#) && css.contains(r#"--kp-mark: url("/assets/kaspa-mark-on-light.svg");"#));
        assert!(css.contains("inset 0 0 0 1px color-mix(in srgb, var(--kv-accent) 45%, transparent)"));
    }

    /// Kaspa Vision's server checks every value of version 1 before their homepage uses it, and
    /// their install stops if one fails (their reply 95, section 2). The same 12 rules, here, so a
    /// change on our side that would trip their check fails our tests first. `dates.zone` and
    /// `dates.tz_min` may be null (KasTax reply 96; update 105).
    #[test]
    fn card_spec_passes_kaspa_visions_check() {
        let home = std::env::temp_dir().join(format!("kp-cardspec-kt-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let lp = crate::prices::LevelPrice { currency: "CAD".into(), amount: 200.0, founding: Some(crate::prices::Founding { amount: 150.0, until_ms: 1_798_786_800_000, tz_min: Some(-420), zone: Some("America/Vancouver".into()) }), lifetime: None, term: None, notice: None };
        crate::prices::save_level_prices(&home, &std::collections::HashMap::from([("x".to_string(), lp)])).unwrap();
        let v = card_spec("kaspa-vision", "plan", &home).unwrap();
        let _ = std::fs::remove_dir_all(&home);
        let keys = |o: &serde_json::Value| { let mut k: Vec<String> = o.as_object().unwrap().keys().cloned().collect(); k.sort(); k };
        let sorted = |a: &[&str]| { let mut k: Vec<String> = a.iter().map(|s| s.to_string()).collect(); k.sort(); k };
        let hex6 = |x: &serde_json::Value| x.as_str().is_some_and(|s| s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit()));
        // 1. Exactly 13 fields.
        assert_eq!(keys(&v), sorted(&["version", "style", "css_sha256", "order", "colors", "fonts", "sizes", "weights", "mark", "perk_marks", "badge_tones", "button", "dates"]));
        // 2.
        assert!(v["version"].is_u64() && v["version"] == 1 && v["style"] == "kaspa-vision");
        let h = v["css_sha256"].as_str().unwrap();
        assert!(h.len() == 64 && h.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
        // 3. Known names, each at most once.
        let order: Vec<&str> = v["order"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
        assert!(order.iter().all(|n| ORDER.contains(n)) && order.iter().collect::<std::collections::HashSet<_>>().len() == order.len());
        // 4. The 16 colours, 6-digit hex, both looks.
        for look in ["night", "day"] {
            assert_eq!(keys(&v["colors"][look]), sorted(&COLOR_NAMES), "{look}");
            assert!(v["colors"][look].as_object().unwrap().values().all(hex6), "{look}");
        }
        // 5.
        assert_eq!(v["fonts"], serde_json::json!({ "head": "Bricolage Grotesque", "body": "IBM Plex Sans" }));
        // 6. Exactly 20 sizes, each in its range.
        let ranges: [(&str, f64, f64); 20] = [("pad", 12., 40.), ("pad_narrow", 12., 40.), ("radius", 0., 32.), ("gap", 4., 24.), ("name", 14., 32.), ("about", 12., 20.), ("badge", 9., 16.), ("amount", 24., 56.), ("unit", 10., 28.), ("offer_radius", 0., 24.), ("per", 10., 20.), ("set_at", 10., 20.), ("note", 10., 20.), ("includes", 10., 20.), ("perk", 10., 20.), ("perk_gap", 2., 20.), ("button_h", 44., 64.), ("button", 12., 20.), ("highlight", 1., 4.), ("offer_pad", 8., 28.)];
        assert_eq!(keys(&v["sizes"]), sorted(&ranges.map(|r| r.0)));
        for (n, lo, hi) in ranges {
            let x = v["sizes"][n].as_f64().unwrap();
            assert!((lo..=hi).contains(&x), "size {n} = {x}");
        }
        // 7.
        for n in ["name", "amount", "unit"] { assert!([600, 700, 800].contains(&v["weights"][n].as_u64().unwrap()), "{n}"); }
        for n in ["includes", "badge", "button"] { assert!([400, 500, 600].contains(&v["weights"][n].as_u64().unwrap()), "{n}"); }
        // 8. Their copies of the mark.
        let m = &v["mark"];
        assert!(m["file"].as_str().unwrap().ends_with(".svg") && m["file_day"].as_str().unwrap().ends_with(".svg"));
        assert_eq!((m["sha256"].as_str(), m["sha256_day"].as_str()), (Some("2fa75c4ca8893ec931e1d9902edd491556e8681bb56a659868b0b9ac16173576"), Some("2b4511cb7caf34ac5e264203db91fef5e1b94ac76dae3535a5bb66b1d3f0681f")));
        assert!((16.0..=40.0).contains(&m["size"].as_f64().unwrap()) && (4.0..=16.0).contains(&m["gap"].as_f64().unwrap()));
        // 9.
        assert!(["check", "none"].contains(&v["perk_marks"].as_str().unwrap()));
        // 10. Exactly the seven tones, [fill, words] in hex, `soft` the only extra.
        assert_eq!(keys(&v["badge_tones"]), sorted(&["warm", "accent", "gold", "green", "red", "purple", "grey"]));
        for (t, o) in v["badge_tones"].as_object().unwrap() {
            assert!(keys(o).iter().all(|k| ["night", "day", "soft"].contains(&k.as_str())), "tone {t}: {:?}", keys(o));
            for look in ["night", "day"] { let p = o[look].as_array().unwrap(); assert!(p.len() == 2 && p.iter().all(hex6), "tone {t} {look}"); }
            assert!(o.get("soft").is_none_or(|s| s == true), "tone {t}");
        }
        assert_eq!(v["badge_tones"]["accent"], serde_json::json!({ "night": ["#17383A", "#49EACB"], "day": ["#D9EAE6", "#0F6B5C"], "soft": true }));
        // 11.
        let b = &v["button"];
        assert_eq!(keys(b), sorted(&["words", "name", "others"]));
        assert!(b["words"].as_str().unwrap().chars().count() <= 40 && b["name"].as_str().unwrap().chars().count() <= 60 && b["name"].as_str().unwrap().matches("{plan}").count() == 1);
        assert!(["outline", "fill"].contains(&b["others"].as_str().unwrap()));
        // 12. `zone` and `tz_min` may each be null, as Kaspa Vision's check allows since their
        // reply 96 (update 105): a site with no early price and no promotion has no zone yet.
        let rule12 = |v: &serde_json::Value| {
            let d = &v["dates"];
            assert!(d["zone"].is_null() || d["zone"].as_str().is_some_and(|z| crate::prices::clean_zone(Some(z)).is_some()), "dates.zone: {d}");
            assert!(d["tz_min"].is_null() || d["tz_min"].as_i64().is_some_and(|m| (-840..=840).contains(&m)), "dates.tz_min: {d}");
            assert_eq!(d["format"], "MMM d, yyyy");
        };
        rule12(&v);
        let bare = std::env::temp_dir().join(format!("kp-cardspec-kt-bare-{}", std::process::id()));
        std::fs::create_dir_all(&bare).unwrap();
        let none = card_spec("kaspa-vision", "plan", &bare).unwrap();
        assert!(none["dates"]["zone"].is_null() && none["dates"]["tz_min"].is_null());
        rule12(&none);
        let _ = std::fs::remove_dir_all(&bare);
    }

    #[test]
    fn card_spec_only_for_kaspa_vision() {
        let home = std::env::temp_dir().join(format!("kp-cardspec-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        assert!(card_spec("kaspass", "plan", &home).is_none());
        assert!(card_spec("open", "plan", &home).is_none());
        let v = card_spec("kaspa-vision", "plan", &home).unwrap();
        assert_eq!(v["version"], 1);
        assert_eq!(v["style"], "kaspa-vision");
        assert_eq!(v["css_sha256"].as_str().unwrap().len(), 64);
        assert_eq!(v["css_sha256"], sha256_hex(CARDS_CSS));
        assert_eq!(v["mark"]["sha256"], "2fa75c4ca8893ec931e1d9902edd491556e8681bb56a659868b0b9ac16173576");
        assert_eq!(v["mark"]["sha256_day"], "2b4511cb7caf34ac5e264203db91fef5e1b94ac76dae3535a5bb66b1d3f0681f");
        assert_eq!(v["colors"]["night"]["save_fill"], "#17383A");
        assert_eq!(v["sizes"]["amount"], 36);
        assert_eq!(v["sizes"]["amount"].to_string(), "36");
        assert_eq!(v["sizes"]["about"], 14.5);
        assert_eq!(v["button"]["words"], "Choose this plan");
        assert_eq!(v["dates"]["format"], "MMM d, yyyy");
        assert!(v["dates"]["tz_min"].is_null(), "no early price and no promotion: no zone");
        // With an early price saved from a B.C. browser, the site's zone is that one.
        let lp = crate::prices::LevelPrice { currency: "CAD".into(), amount: 200.0, founding: Some(crate::prices::Founding { amount: 150.0, until_ms: 1_798_786_800_000, tz_min: Some(-420), zone: Some("America/Vancouver".into()) }), lifetime: None, term: None, notice: None };
        crate::prices::save_level_prices(&home, &std::collections::HashMap::from([("x".to_string(), lp)])).unwrap();
        let v = card_spec("kaspa-vision", "plan", &home).unwrap();
        assert_eq!(v["dates"], serde_json::json!({ "zone": "America/Vancouver", "tz_min": -420, "format": "MMM d, yyyy" }));
        let _ = std::fs::remove_dir_all(&home);
    }
}
