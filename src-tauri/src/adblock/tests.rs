use super::*;

#[test]
fn configuration_accepts_only_known_lists_and_https_sources() {
    let config = Config {
        lists: vec!["easylist".into(), "unknown".into(), "easylist".into()],
        custom_list_urls: vec![" https://lists.example/a.txt ".into(), String::new()],
        ..Config::default()
    }
    .validated()
    .unwrap();
    assert_eq!(config.lists, ["easylist"]);
    assert_eq!(config.custom_list_urls, ["https://lists.example/a.txt"]);
    for url in ["http://lists.example/a.txt", "file:///c:/a.txt", "nonsense"] {
        let config = Config {
            custom_list_urls: vec![url.into()],
            ..Config::default()
        };
        assert!(config.validated().is_err(), "{url}");
    }
}

#[test]
fn build_uses_cached_lists_and_reports_missing_ones() {
    let root = tempfile::tempdir().unwrap();
    let config = Config {
        lists: vec!["easylist".into(), "easyprivacy".into()],
        custom_rules: "||mine.test^".into(),
        ..Config::default()
    };
    std::fs::write(cache_path(root.path(), SOURCES[0].1), "||listed.test^").unwrap();
    let (engine, missing) = build(root.path(), &config);
    assert_eq!(missing, [SOURCES[1].1]);
    let blocks = |url| engine.should_block(url, "https://page.example/", engine::SCRIPT);
    assert!(blocks("https://listed.test/a"));
    assert!(blocks("https://mine.test/a"));
    assert!(
        !blocks("https://doubleclick.net/a"),
        "built-in was not selected"
    );
}

#[test]
fn per_service_and_global_switches() {
    let state = Adblock::default();
    assert!(state.engine_for("a").is_none());
    let mut config = Config {
        disabled_services: vec!["b".into()],
        ..Config::default()
    };
    *state.live.write().unwrap() = Some(Live {
        config: config.clone(),
        engine: Arc::new(Engine::default()),
    });
    assert!(state.engine_for("a").is_some());
    assert!(state.engine_for("b").is_none());
    config.enabled = false;
    state.live.write().unwrap().as_mut().unwrap().config = config;
    assert!(state.engine_for("a").is_none());
}

#[test]
fn commands_are_shell_only() {
    for command in ["get_adblock", "set_adblock", "update_filter_lists"] {
        assert!(crate::ipc_security::command_allowed("main", command));
        assert!(!crate::ipc_security::command_allowed("svc-mail", command));
    }
}
