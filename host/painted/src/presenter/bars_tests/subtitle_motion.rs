use super::*;

#[test]
fn late_subtitle_moves_the_painted_title_and_fades_to_authored_opacity() {
    // Separate the two lines by colour so we can sample the reader's actual pixels.
    let src = DETAIL_APP
        .replace(
            "header testId=\"detail-header\"",
            "header background-color=\"#ffffff\" testId=\"detail-header\"",
        )
        .replace("text heading role", "text heading color=\"#ff0000\" role")
        .replace(
            "text sub testId",
            "text sub color=\"#0000ff\" opacity=0.5 testId",
        );
    for (scale, dir) in [(1.0, "ltr"), (2.0, "rtl")] {
        let (mut p, pictures) = barred(&src.replace(
            "header background",
            &format!("header direction=\"{dir}\" background"),
        ));
        assert_eq!(p.set_device(&device_at(scale)), None);
        tap(&mut p, "open-detail").unwrap();
        p.tick(p.host().now() + 1000.);
        let paint = |p: &mut Presenter<Nothing>| {
            p.reader_bars(1.).expect("a new bar picture");
            pictures.borrow_mut().pop().unwrap()
        };
        let title_y = |pic: &Pixmap| {
            pic.pixels()
                .iter()
                .position(|c| c.red() > c.blue())
                .unwrap()
                / pic.width() as usize
        };
        let subtitle = |pic: &Pixmap| {
            pic.pixels()
                .iter()
                .map(|c| c.blue().saturating_sub(c.red()))
                .max()
                .unwrap()
        };
        let pair = paint(&mut p);
        assert!(!p.needs_animation_frame());
        assert!((120..=130).contains(&subtitle(&pair)));
        tap(&mut p, "clear-sub").unwrap();
        let single = paint(&mut p);
        let targets = |p: &mut Presenter<Nothing>| {
            p.bars()
                .0
                .unwrap()
                .targets
                .iter()
                .map(|t| t.rect)
                .collect::<Vec<_>>()
        };
        let before = targets(&mut p);
        tap(&mut p, "restore-sub").unwrap();
        let start = p.host().now();
        let first = paint(&mut p);
        assert_eq!(title_y(&first), title_y(&single));
        assert_eq!(subtitle(&first), 0);
        if scale == 1.0 {
            assert_eq!(targets(&mut p), before);
        }
        assert!(p.needs_animation_frame());
        assert!(p.reader_bars(1.).is_none());
        assert_eq!(p.reader_clock(start + 125., true, true), None);
        let mid = paint(&mut p);
        assert!(title_y(&pair) < title_y(&mid) && title_y(&mid) < title_y(&single));
        assert!((60..=66).contains(&subtitle(&mid)));
        assert!(p.needs_animation_frame());
        assert_eq!(p.reader_clock(start + 250., true, true), None);
        assert!(paint(&mut p).data() == pair.data());
        assert!(!p.needs_animation_frame());
        tap(&mut p, "alt-sub").unwrap();
        assert_eq!(title_y(&paint(&mut p)), title_y(&pair));
        assert!(!p.needs_animation_frame());
        p.tick(start + 500.);
        assert!(p.reader_bars(1.).is_none());
    }
}

#[test]
fn a_late_subtitle_skips_reduced_motion_and_stops_on_back() {
    let src = DETAIL_APP.replace(r#"state sub = "Android 16 · Pixel 7""#, r#"state sub = """#);
    let (mut p, pictures) = barred(&src);
    let mut preferences = p.host().runner().viewport().preferences;
    preferences.reduced_motion = true;
    assert_eq!(p.set_preferences(preferences), None);
    tap(&mut p, "open-detail").unwrap();
    p.reader_bars(1.).unwrap();
    tap(&mut p, "restore-sub").unwrap();
    p.reader_bars(1.).unwrap();
    let pair = pictures.borrow_mut().pop().unwrap();
    assert!(!p.needs_animation_frame());

    preferences.reduced_motion = false;
    assert_eq!(p.set_preferences(preferences), None);
    tap(&mut p, "blank-sub").unwrap();
    p.reader_bars(1.).unwrap();
    tap(&mut p, "restore-sub").unwrap();
    p.reader_bars(1.).unwrap();
    assert!(p.needs_animation_frame());
    let now = p.host().now();
    p.tick(now + 100.);
    p.reader_bars(1.).unwrap();
    assert!(pictures.borrow().last().unwrap().data() != pair.data());
    let (nodes, _, _) = p.access_tree();
    assert_eq!(nodes[1].role, role::HEADING);
    assert_eq!(nodes[2].name, "Android 16 · Pixel 7");
    assert!(p.system_back(p.host().now()));
    p.run_commands(|| Nothing);
    p.reader_bars(1.).unwrap();
    assert!(!p.subtitle_moving());
    p.tick(now + 1000.);
    p.reader_bars(1.);
    assert_eq!(top(&mut p).title, "Home");
    assert!(!p.needs_animation_frame());
}
