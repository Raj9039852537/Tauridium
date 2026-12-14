use super::*;

const HEADER: &str = "// ==UserScript==
// @name         Contacts
// @match        https://web.whatsapp.com/*
// @run-at       document-start
// @grant        GM_xmlhttpRequest
// @connect      127.0.0.1
// @connect      localhost
// ==/UserScript==
";

fn url(value: &str) -> tauri::Url {
    tauri::Url::parse(value).unwrap()
}

#[test]
fn reads_the_header_and_matches_pages() {
    let meta = parse(HEADER).unwrap();
    assert_eq!(meta.name, "Contacts");
    assert_eq!(meta.run_at, "document-start");
    assert!(meta.matches("https://web.whatsapp.com/"));
    assert!(meta.matches("https://web.whatsapp.com/a?b=1#c"));
    assert!(!meta.matches("https://web.whatsapp.com.evil.test/"));
    assert!(!meta.matches("http://web.whatsapp.com/"));
}

#[test]
fn supports_wildcards_and_excludes() {
    let meta = parse(
        "// ==UserScript==\n// @name a\n// @match *://*.example.com/*\n\
         // @exclude *private*\n// @require https://x.test/a.js\n// ==/UserScript==",
    )
    .unwrap();
    assert!(meta.matches("https://example.com/"));
    assert!(meta.matches("http://a.example.com:8080/x"));
    assert!(!meta.matches("https://badexample.com/"));
    assert!(!meta.matches("https://example.com/private"));
    assert_eq!(meta.warnings.len(), 1);
}

#[test]
fn refuses_scripts_that_cannot_run() {
    assert!(parse("alert(1)").is_err());
    assert!(parse("// ==UserScript==\n// @name a\n// ==/UserScript==").is_err());
}

#[test]
fn requests_are_limited_to_connect_hosts() {
    let meta = parse(HEADER).unwrap();
    let page = url("https://web.whatsapp.com/");
    let allowed = |target| network::allowed(&meta, &page, &url(target));
    assert!(allowed("http://127.0.0.1:5001/contacts/cantactz?q=a"));
    assert!(allowed("http://localhost:5001/"));
    assert!(!allowed("https://example.com/"));
    assert!(!allowed("file:///etc/passwd"));
}

#[test]
fn stores_scripts_and_authorises_only_their_token() {
    let dir = std::env::temp_dir().join(format!("gm-{}", random().unwrap()));
    let path = dir.join("userscripts.json");
    let state = Userscripts::default();
    state.put(&path, None, format!("{HEADER}go();")).unwrap();
    let script = state.snapshot(&path).remove(0);
    let token = state.token(&script.id).unwrap();
    let page = "https://web.whatsapp.com/";
    assert!(state.authorise(&path, &token, page).is_some());
    assert!(state.authorise(&path, "guess", page).is_none());
    assert!(state
        .authorise(&path, &token, "https://evil.test/")
        .is_none());
    state
        .set_value(&path, &script.id, "k".into(), Some("1".into()))
        .unwrap();
    assert_eq!(Userscripts::default().snapshot(&path)[0].values["k"], "1");
    let code = injection(&script, &parse(&script.source).unwrap(), &token, "r");
    assert!(code.contains("go();") && !code.contains("__CONFIG__"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn blocked_hosts_produce_an_error_reply() {
    let request = network::Request {
        id: "1".into(),
        reply: "r".into(),
        method: "GET".into(),
        url: "https://example.com/".into(),
        headers: Default::default(),
        data: None,
        binary: false,
        timeout: 0.0,
    };
    let reply = tauri::async_runtime::block_on(network::run(
        parse(HEADER).unwrap(),
        url("https://web.whatsapp.com/"),
        request,
    ));
    assert!(reply["error"].as_str().unwrap().contains("@connect"));
}
