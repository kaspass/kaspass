//! The KasPass guide: one long, plain page that explains everything, for people and for AI
//! assistants. Written once in Markdown (`web/guide.md`), served three ways:
//! - `/guide`: the page, rendered to HTML on the server, so it reads without scripts;
//! - `/guide.md`: the same text as Markdown, for AI assistants and anyone who wants plain text;
//! - `/llms.txt`: a short pointer to both, where AI tools look first.

use axum::http::{HeaderMap, header};
use axum::response::{Html, IntoResponse};
use std::sync::OnceLock;

pub(crate) const GUIDE_MD: &str = include_str!("../../web/guide.md");
const GUIDE_SHELL: &str = include_str!("../../web/guide.html");

/// The guide as HTML (rendered once). Headings keep the ids written in the Markdown (`{#id}`),
/// so links like `/guide#refunds` stay stable; tables scroll sideways on a phone.
pub(crate) fn guide_html() -> &'static str {
    static HTML: OnceLock<String> = OnceLock::new();
    HTML.get_or_init(|| {
        use pulldown_cmark::{Options, Parser, html};
        let mut opts = Options::empty();
        opts.insert(Options::ENABLE_TABLES);
        opts.insert(Options::ENABLE_HEADING_ATTRIBUTES);
        let mut body = String::new();
        html::push_html(&mut body, Parser::new_ext(GUIDE_MD, opts));
        let body = body.replace("<table>", r#"<div class="tablewrap"><table>"#).replace("</table>", "</table></div>");
        GUIDE_SHELL.replacen("<!--GUIDE-->", &body, 1)
    })
}

pub(crate) async fn guide_page(axum::extract::State(s): axum::extract::State<super::AppState>, headers: HeaderMap) -> impl IntoResponse {
    let html = if super::home::is_home(&headers) {
        // On KasPass's own site, KasPass's own look (as the help page does).
        guide_html().replacen("<link rel=\"stylesheet\" href=\"/brand/fonts.css\">\n<link rel=\"stylesheet\" href=\"/brand/theme.css\">", super::HELP_KASPASS_LOOK, 1)
    } else {
        super::creator_look(&s, guide_html())
    };
    ([(header::CACHE_CONTROL, "public, max-age=300"), (header::VARY, "Host")], Html(html))
}

pub(crate) async fn guide_markdown() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/markdown; charset=utf-8"), (header::CACHE_CONTROL, "public, max-age=300")], GUIDE_MD)
}

/// The text of `/llms.txt`.
const TXT: &str = "# KasPass\n\n> Memberships on the Kaspa blockchain. This site runs KasPass: each member's pass is a coin they own on Kaspa's L1, payments go straight to the creator's payout vault, and the contracts enforce the core rules (the site's server signs each day's price within them).\n\n## Docs\n\n- [The KasPass guide](/guide.md): everything in one plain-text page: the creator dashboard tab by tab, joining and managing a membership, how the contracts work, what is fixed and what can change, money and refunds, promotions, Telegram, Discord, linking from other sites, and common messages. Each section has a stable anchor, for example /guide#refunds.\n- [The same guide as a web page](/guide)\n- [Quick help for members](/help): a short page for people joining. Its section on paying by QR code applies on test networks only.\n";

pub(crate) async fn llms_txt() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "public, max-age=300")], TXT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heading_ids() -> Vec<String> {
        GUIDE_MD.lines().filter(|l| l.starts_with('#')).filter_map(|l| l.split("{#").nth(1).map(|r| r.trim_end_matches('}').trim().to_string())).collect()
    }

    #[test]
    fn guide_headings_have_unique_ids_and_links_resolve() {
        let ids = heading_ids();
        let mut seen = std::collections::HashSet::new();
        for id in &ids { assert!(seen.insert(id.clone()), "duplicate heading id {id}"); }
        for h in GUIDE_MD.lines().filter(|l| l.starts_with("## ") || l.starts_with("### ")) {
            assert!(h.contains("{#"), "heading without a stable id: {h}");
        }
        // Every in-page link points at a heading that exists.
        for part in GUIDE_MD.split("](#").skip(1) {
            let id = part.split(')').next().unwrap();
            assert!(seen.contains(id), "link to missing section #{id}");
        }
        let html = guide_html();
        assert!(html.contains(r#"<h3 id="refunds">"#) && html.contains(r#"<h2 id="money">"#) && html.contains("<div class=\"tablewrap\"><table>"));
        assert!(!html.contains("<!--GUIDE-->") && !html.contains("{#"));
    }

    /// The rules-file section's example is a real, working rules file (the same as the one in
    /// `examples/`), and it names every rule the server accepts.
    #[test]
    fn guide_holder_club_example_is_valid() {
        let sec = GUIDE_MD.split("{#holder-club-rules}").nth(1).expect("the holder club rules section");
        let json = sec.split("```json").nth(1).and_then(|x| x.split("```").next()).expect("an example");
        let rules: crate::clubs::Rules = serde_json::from_str(json).expect("the guide's example parses");
        crate::clubs::Club::from_rules(rules.clone(), Some([("1".to_string(), 3u64), ("2".to_string(), 900)].into_iter().collect()), std::path::Path::new(".")).expect("the guide's example is accepted");
        let file: serde_json::Value = serde_json::from_str(include_str!("../../examples/club-rules-example.json")).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(json).unwrap(), file, "the guide's example and examples/club-rules-example.json differ");
        for r in ["min_tokens", "min_credits", "owns_band", "owns_token", "has_pass", "holds_nft", "holds_token", "holds_kcc20", "any_of", "all_of"] {
            assert!(sec.contains(&format!("`{r}`")), "the guide doesn't explain the {r} rule");
        }
        // The dashboard's "Download an example" file is the same club.
        let dash = include_str!("../../web/dashboard.js");
        assert!(dash.contains(r#"club: "Bitcoin the Turtle""#));
        assert!(include_str!("../../web/dashboard.html").contains(r#"href="/guide#holder-club-rules""#));
    }

    /// Every panel in the dashboard is explained in the guide, so a new panel can't ship
    /// without its help. (Fable reviews the guide's accuracy now and then; this only checks
    /// that nothing is missing.)
    #[test]
    fn guide_mentions_every_dashboard_panel() {
        let dash = include_str!("../../web/dashboard.html");
        let guide = GUIDE_MD.to_lowercase();
        let mut missing = vec![];
        for part in dash.split("<h2").skip(1) {
            let inner = part.split_once('>').map(|x| x.1).unwrap_or("");
            let title = inner.split("</h2>").next().unwrap_or("");
            let mut text = String::new();
            let mut tag = false;
            for c in title.chars() { match c { '<' => tag = true, '>' => tag = false, _ if !tag => text.push(c), _ => {} } }
            let text = text.trim().replace("&amp;", "&");
            if text.is_empty() { continue; }
            let key = text.split(" (").next().unwrap().to_lowercase();
            if !guide.contains(&key) { missing.push(text); }
        }
        assert!(missing.is_empty(), "the guide doesn't mention these dashboard panels: {missing:?}");
    }

    /// One section of the guide, from its heading to the next heading.
    fn section(id: &str) -> &'static str {
        let rest = GUIDE_MD.split(&format!("{{#{id}}}")).nth(1).unwrap_or_else(|| panic!("no section #{id}"));
        let end = [rest.find("\n## "), rest.find("\n### ")].into_iter().flatten().min().unwrap_or(rest.len());
        &rest[..end]
    }

    /// The wallet wording from KasTax reply 81 (a pass is a coin the member owns, not something
    /// "in" the wallet) and sentences the guide check found wrong stay gone (103, GA102 G2, G4, G5,
    /// G7, G8, G9, G27).
    #[test]
    fn guide_llms_and_help_use_current_wording() {
        let help = include_str!("../../web/help.html");
        for (name, text) in [("the guide", GUIDE_MD), ("/llms.txt", TXT), ("/help", help)] {
            let lower = text.to_lowercase();
            for old in ["in their own wallet", "lives there", "still in it"] {
                assert!(!lower.contains(old), "{name} still says \"{old}\"");
            }
        }
        for old in [
            "written into the plan's contracts",
            "**Prepay cap**",
            "For token rules a claim limit is required",
            "a commitment that costs more than lifetime",
            "every one of these choices",
            "update 85, November 17",
        ] {
            assert!(!GUIDE_MD.contains(old), "the guide still says \"{old}\"");
        }
        assert!(!section("tab-settings").contains("Launch a new membership"), "Settings has no Launch a new membership (G9)");
        assert!(TXT.contains("a coin they own on Kaspa's L1") && TXT.contains("test networks only"));
    }

    /// The help page's QR section is in the HTML hidden, so readers without scripts (AI tools,
    /// which /llms.txt sends to /help) don't see a payment that's off on mainnet; help.js shows it
    /// only where the site takes QR payments (103, GA102 G6).
    #[test]
    fn help_qr_section_starts_hidden() {
        let help = include_str!("../../web/help.html");
        assert!(help.contains(r#"<section id="qr" hidden>"#), "the QR section must start hidden");
        assert!(help.contains("test networks only") && !help.contains("within the hour"));
        let js = include_str!("../../web/help.js");
        assert!(js.contains("o.payin === true") && !js.contains(r#"getElementById("qr").hidden = true"#));
    }

    /// "Fixed forever" names the same ten lines as the dashboard's Locked-in box (`renderLock`),
    /// so the two can't drift apart again (103, GA102 G2).
    #[test]
    fn guide_fixed_list_matches_locked_in_box() {
        let dash = include_str!("../../web/dashboard.js");
        let body = dash.split("function renderLock").nth(1).expect("renderLock");
        let rows = body.split("const rows = [").nth(1).and_then(|x| x.split("];").next()).expect("the box's rows");
        let labels: Vec<&str> = rows.lines().filter_map(|l| l.trim().strip_prefix("[\"")).filter_map(|l| l.split('"').next()).collect();
        assert_eq!(labels.len(), 10, "the Locked-in box's rows: {labels:?}");
        let sec = section("fixed-at-launch");
        let missing: Vec<_> = labels.iter().filter(|l| !sec.contains(&format!("**{l}"))).collect();
        assert!(missing.is_empty(), "#fixed-at-launch doesn't name these Locked-in lines: {missing:?}");
    }

    /// First-time setup quotes the buttons and messages a creator sees since 102, and each still
    /// exists in the dashboard (103, GA102 G1). Stream mode says which boxes stay readable (G3).
    #[test]
    fn guide_setup_and_stream_mode_match_the_dashboard() {
        let dash = [include_str!("../../web/dashboard.js"), include_str!("../../web/dashboard.html"), include_str!("../../web/walk.js")].concat();
        let setup = section("setup");
        for words in ["Create my first plan", "Press again: these can't be changed later", "Press again to save", "Type the price members pay each period first", "Skip this step", "Not now"] {
            assert!(setup.contains(words), "#setup doesn't say \"{words}\"");
            assert!(dash.contains(words), "the dashboard no longer says \"{words}\": update the guide");
        }
        assert!(setup.contains("within 15 seconds") && setup.contains("Skipped by itself") && setup.contains("ticks by itself") && setup.contains("seven steps"));
        let stream = section("stream-mode");
        assert!(stream.contains("stay readable") && stream.contains("Name box in Plans"), "#stream-mode doesn't say which boxes stay readable");
        assert!(include_str!("../../web/stream.js").contains("data-public"));
    }

    /// Update 104, the shared price card: partner sites can read `card_spec`, the automatic badges'
    /// tones and the offer's time zone, and the guide says the mark is Kaspa's official one.
    #[test]
    fn guide_describes_the_shared_card() {
        let partner = section("partner-sites");
        for want in ["`card_spec`", "`css_sha256`", "`warm` for the early price", "`accent` for the saving", "`GET /v1/promo` (the running promotion; since update 104 with `tz_min` and `zone`", "\"Dec 31, 2026\""] {
            assert!(partner.contains(want), "#partner-sites doesn't say {want}");
        }
        assert!(!partner.contains("empty for an automatic badge"), "#partner-sites still says automatic badges have no tone");
        assert!(section("currency-display").contains("official Kaspa mark"));
        assert!(GUIDE_MD.contains("Updated for update 110."));
    }

    /// Update 109: the guide says Skip ahead also opens for a stuck test site (never on mainnet),
    /// that Renew only opens inside the renewing-early window, and where a one-plan site shows a
    /// plan's lines.
    #[test]
    fn guide_describes_update_109() {
        let row = GUIDE_MD.lines().find(|l| l.contains("can't keep up with the test network")).expect("the stuck test site row");
        assert!(row.contains("moves every plan to the newest block") && row.contains("never opens on mainnet"), "{row}");
        assert!(section("renewing").contains("only inside the plan's renewing-early window"));
        assert!(GUIDE_MD.contains("a site with a single plan shows them in one card above the sign-in box"));
    }

    /// Update 107: the Skip ahead message row says where it goes on each network.
    #[test]
    fn guide_says_where_skip_ahead_goes_on_each_network() {
        let row = GUIDE_MD.lines().find(|l| l.contains("fell too far behind the network to catch up")).expect("the message row");
        assert!(row.contains("oldest block the node still keeps on mainnet"), "{row}");
        assert!(row.contains("on a test network it moves to the newest block"), "{row}");
        assert!(row.contains("still sign in to your dashboard while the site is behind"), "{row}");
    }

    /// Update 106: the guide names the daily counts' endpoint and every field (they're public API
    /// for partners), says what's kept and what isn't, and where the creator sees and shares them.
    #[test]
    fn guide_describes_daily_counts() {
        let partner = section("partner-sites");
        assert!(partner.contains("`GET /v1/counts?days=30`"), "#partner-sites doesn't name /v1/counts");
        for f in super::super::counts::EVENTS.iter().chain(["version", "tz_min", "zone", "read_ms", "counting_since", "events", "days", "date"].iter()) {
            assert!(partner.contains(&format!("`{f}`")), "#partner-sites doesn't list `{f}`");
        }
        assert!(section("safety").contains("No cookies, no wallets, no addresses"));
        assert!(section("tab-overview").contains("Visitors, last 30 days") && section("tab-overview").contains("approximate"));
        assert!(section("tab-settings").contains("Share your daily visitor counts"));
    }
}
