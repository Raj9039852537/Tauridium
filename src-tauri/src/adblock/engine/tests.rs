use super::*;

const BUILTIN: &str = include_str!("../builtin.txt");

fn engine(rules: &str) -> Engine {
    Engine::compile([rules])
}

fn blocks(engine: &Engine, url: &str) -> bool {
    engine.should_block(url, "https://page.example/", SCRIPT)
}

#[test]
fn domain_anchor_matches_hosts_and_subdomains_only() {
    let e = engine("||ads.example.org^");
    assert!(blocks(&e, "https://ads.example.org/a.js"));
    assert!(blocks(&e, "https://eu.ADS.example.org:443/a.js"));
    assert!(blocks(&e, "https://ads.example.org"));
    assert!(!blocks(&e, "https://badads.example.org/a.js"));
    assert!(!blocks(&e, "https://ads.example.org.evil.test/a.js"));
    assert!(!blocks(&e, "https://safe.test/?u=ads.example.org/"));
}

#[test]
fn wildcards_separators_and_anchors() {
    let e = engine("/banner/*/img^\n|https://start.test/\n.swf|\nfoo*bar.js");
    assert!(blocks(&e, "https://a.test/banner/x/img?1"));
    assert!(blocks(&e, "https://a.test/banner/x/img"));
    assert!(!blocks(&e, "https://a.test/banner/img"));
    assert!(!blocks(&e, "https://a.test/banner/x/imgs"));
    assert!(blocks(&e, "https://start.test/x"));
    assert!(!blocks(&e, "https://a.test/?https://start.test/"));
    assert!(blocks(&e, "https://a.test/movie.swf"));
    assert!(!blocks(&e, "https://a.test/movie.swf?x"));
    assert!(blocks(&e, "https://a.test/foo-1-bar.js"));
}

#[test]
fn options_restrict_type_party_and_page() {
    let e = engine(
        "||t.test^$third-party,script\n||d.test^$domain=page.example|~sub.page.example\n\
         ||u.test^$redirect=noop\n||n.test^$~image",
    );
    assert!(e.should_block("https://t.test/x", "https://page.example/", SCRIPT));
    assert!(!e.should_block("https://t.test/x", "https://page.example/", IMAGE));
    assert!(!e.should_block("https://t.test/x", "https://www.t.test/", SCRIPT));
    assert!(blocks(&e, "https://d.test/x"));
    assert!(!e.should_block("https://d.test/x", "https://sub.page.example/", SCRIPT));
    assert!(!e.should_block("https://d.test/x", "https://other.test/", SCRIPT));
    assert!(!blocks(&e, "https://u.test/x"), "unsupported option");
    assert!(blocks(&e, "https://n.test/x"));
    assert!(!e.should_block("https://n.test/x", "https://page.example/", IMAGE));
}

#[test]
fn exceptions_override_blocks_and_document_exceptions_cover_pages() {
    let e = engine("||ads.test^\n@@||ads.test/ok.js\n@@||trusted.test^$document");
    assert!(blocks(&e, "https://ads.test/bad.js"));
    assert!(!blocks(&e, "https://ads.test/ok.js"));
    assert!(!e.should_block("https://ads.test/bad.js", "https://trusted.test/x", SCRIPT));
}

#[test]
fn country_suffixes_do_not_make_unrelated_sites_first_party() {
    let e = engine("||tracker.co.uk^$third-party");
    assert!(e.should_block("https://tracker.co.uk/x", "https://shop.co.uk/", SCRIPT));
    assert!(!e.should_block(
        "https://cdn.tracker.co.uk/x",
        "https://www.tracker.co.uk/",
        SCRIPT
    ));
}

#[test]
fn overbroad_and_malformed_rules_are_ignored() {
    let e = engine("*\n^\n||\n$script\nab\n@@\n");
    assert_eq!(e.rule_count(), 0);
}

#[test]
fn cosmetic_rules_respect_domains_exceptions_and_reject_injection() {
    let e = engine(
        "##.generic\n~off.test##.most\nnews.test##.rail\nnews.test#@#.generic\n\
         ##a{}body{background:url(//x)}\n##.x/*\n##div[title=\"a\n##p:has-text(ad)",
    );
    let css = e.cosmetic_css("https://www.news.test/a");
    assert!(css.contains(".rail{display:none!important}\n"));
    assert!(css.contains(".most") && !css.contains(".generic"));
    assert!(!css.contains("background") && !css.contains("/*") && !css.contains("has-text"));
    assert!(!css.contains("title"));
    let off = e.cosmetic_css("https://off.test/");
    assert!(off.contains(".generic") && !off.contains(".most") && !off.contains(".rail"));
}

#[test]
fn builtin_list_keeps_sift_behaviour() {
    let e = engine(BUILTIN);
    let youtube = "https://www.youtube.com/watch?v=1";
    let block = |url, page| e.should_block(url, page, XHR);
    assert!(block(
        "https://doubleclick.net/pixel.js",
        "https://example.com/"
    ));
    assert!(!block("https://example.com/app.js", "https://example.com/"));
    assert!(block("https://www.youtube.com/api/stats/ads?v=1", youtube));
    assert!(block(
        "https://www.youtube.com/api/stats/qoe?x=1&adformat=2",
        youtube
    ));
    assert!(!block(
        "https://static.doubleclick.net/instream/ad_status.js",
        youtube
    ));
    assert!(block(
        "https://api-v2.soundcloud.com/audio-ads?track=1",
        "https://soundcloud.com/a"
    ));
    assert!(!block(
        "https://www.youtube.com/youtubei/v1/player",
        youtube
    ));
    assert!(e.cosmetic_css(youtube).contains("ytd-ad-slot-renderer"));
}

#[test]
fn large_lists_stay_indexed_and_fast() {
    let mut rules = String::new();
    for i in 0..60_000 {
        rules.push_str(&format!("||host{i}.example^\n/path{i}/ad.\n"));
    }
    let e = engine(&rules);
    assert!(e.block.untokenized.is_empty());
    let started = std::time::Instant::now();
    for _ in 0..2_000 {
        assert!(!blocks(&e, "https://cdn.safe.test/assets/app.js?v=12"));
    }
    assert!(blocks(&e, "https://host59999.example/x"));
    assert!(blocks(&e, "https://safe.test/path7/ad.png"));
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}
