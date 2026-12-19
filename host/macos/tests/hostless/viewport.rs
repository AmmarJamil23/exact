use exact_macos::{
    build::{emit_links, select_for_plan},
    MacosAppConfig,
};

#[test]
fn seeded_appkit_viewport_uses_the_sessions_own_apple_bridge() {
    let cfg = MacosAppConfig::defaults_for("shop");
    for child in ["text \"Shop\"", "button \"Buy\" press=buy"] {
        let plan = contract::compile(&format!(
            "component App\n  state n = 0\n  action buy\n    n = n + 1\n  view\n    main viewport-fit=\"cover\" padding-top=\"env(safe-area-inset-top)\"\n      {child}\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &cfg, true);
        let (_, links) = emit_links(&selected);
        let connected = |swift: &str| {
            swift.contains("exact_session_resize_with_insets(")
                && swift.contains("exact_session_viewport_cover(")
        };
        assert!(connected(&links), "missing AppKit safe area for {child}");
        assert!(!connected(&links.replace(
            "exact_session_resize_with_insets(",
            "exact_session_resize("
        )));
        if child.starts_with("button") {
            assert!(links.contains(
                "let exact_session_resize_with_insets = exact_clock_shown_resize_with_insets"
            ));
        }
    }
    let plain =
        contract::compile("component App\n  view\n    text \"viewport-fit=cover\"\n").unwrap();
    let (_, links) = emit_links(&select_for_plan(&plain, &cfg, true));
    assert!(!links.contains("safeAreaInsets"));
    assert!(!links.contains("exact_session_resize_with_insets"));
}
