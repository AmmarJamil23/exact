#[test]
fn native_tab_icons_link_only_their_readers() {
    let source = r#"routes nav
  tab home "/"
  tab saved "/saved"
component App
  action pick(name: string)
    nav = select(nav, name)
  view
    row role="tablist"
      button role="tab" press=pick("home")
        image "symbol:house" alt=""
        text "Home"
      button role="tab" press=pick("saved")
        image "symbol:star" alt=""
        text "Saved"
"#;
    for (icon, native) in [
        ("symbol:house", true),
        ("assets/icons/home.png", true),
        ("assets/icons/home.jpg", false),
        ("assets/../home.png", false),
        ("https://example.org/home.png", true),
    ] {
        let plan = contract::compile(&source.replace("symbol:house", icon)).unwrap();
        let remote = icon.starts_with("https:");
        assert_eq!(
            exact_core_link::native_tab_hosts(&plan, true),
            (native, remote)
        );
        assert_eq!(
            exact_core_link::native_tab_hosts(&plan, false),
            (native && !remote, false)
        );
        let links = exact_core_link::emit_uikit(&plan, true, false, true, false).unwrap();
        assert_eq!(links.contains(".with_tab_images()"), remote);
    }
    let other = source.replace(
        "        text \"Home\"",
        "        column\n          image \"https://example.org/a\"\n          text \"Home\"",
    );
    let plan = contract::compile(&other).unwrap();
    assert_eq!(
        exact_core_link::native_tab_hosts(&plan, true),
        (true, false)
    );
}
