#[test]
fn native_tabs_link_remote_icons_only_for_https_or_live_sources() {
    let source = r#"routes nav
  tab home "/"
  tab saved "/saved"
component App
  state avatar = "symbol:house"
  action pick(name: string)
    nav = select(nav, name)
  view
    column
      image "https://example.org/banner.png" alt=""
      row role="tablist"
        button role="tab" press=pick("home")
          image avatar alt=""
          text "Home"
        button role="tab" press=pick("saved")
          image "symbol:star" alt=""
          text "Saved"
"#;
    for (icon, native, remote) in [
        ("symbol:house", true, false),
        ("assets/icons/home.png", true, false),
        ("assets/icons/home.jpg", false, false),
        ("assets/../home.png", false, false),
        ("https://example.org/home.png", true, true),
        ("HTTPS://example.org/photo", true, true),
        ("https://", false, false),
        ("https:///photo", false, false),
        ("http://example.org/home.png", false, false),
    ] {
        let plan =
            contract::compile(&source.replace("image avatar", &format!("image {icon:?}"))).unwrap();
        assert_eq!(
            exact_core_link::plan_uses_native_tab_bar(&plan),
            native,
            "{icon}"
        );
        assert_eq!(
            exact_core_link::native_tabs(&plan).remote_icons,
            remote,
            "{icon}"
        );
    }
    let dynamic = contract::compile(source).unwrap();
    assert!(exact_core_link::native_tabs(&dynamic).remote_icons);
    let custom =
        contract::compile(&source.replace("row role", "row appearance=\"none\" role")).unwrap();
    assert!(!exact_core_link::native_tabs(&custom).remote_icons);
}
