use super::*;
use exact_engine_api::{InsetViewport, WindowInsets};

fn insets(top: f32) -> SafeAreaInsets {
    SafeAreaInsets {
        top,
        ..Default::default()
    }
}

#[test]
fn window_content_and_display_do_not_follow_view_clearance() {
    let plan = compile(
        r#"
component App
  view
    column padding-top=100
      column height="var(--exact-window-content-safe-area-inset-top, 1px)" testId="content"
      column height="var(--exact-screen-safe-area-inset-top, 9px)" testId="screen"
      column height="env(safe-area-inset-top)" testId="view"
"#,
    );
    let viewport = sample_at(720., 620.).viewport();
    let mut engine = CoreEngine::new(&plan, 1, host(viewport)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    for (content, screen, view) in [
        (None, None, 12.),
        (Some(0.), Some(0.), 12.),
        (Some(58.5), Some(0.), 12.),
        (Some(58.5), Some(32.), 12.),
        (Some(58.5), Some(32.), 82.),
        (Some(58.5), None, 82.),
        (None, None, 0.),
    ] {
        let extra = WindowInsets {
            content: content.map(insets),
            screen: screen.map(insets),
        };
        assert_eq!(
            engine.resize_with_window_insets(viewport, insets(view), extra),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        for (name, expected) in [
            ("content", content.unwrap_or(1.)),
            ("screen", screen.unwrap_or(9.)),
            ("view", view),
        ] {
            assert_eq!(node_frame(&mut engine, &scene, name).3, expected, "{name}");
        }
        let pass = engine.viewport_layout_pass();
        let bad = WindowInsets {
            content: Some(insets(f32::NAN)),
            ..extra
        };
        assert_eq!(
            engine.resize_with_window_insets(viewport, insets(14.), bad),
            Verdict::AppRefused
        );
        assert_eq!(
            engine.resize_with_window_insets(viewport, insets(view), extra),
            Verdict::Idle
        );
        assert_eq!(engine.viewport_layout_pass(), pass);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

#[cfg(exact_native)]
#[test]
fn action_frames_follow_the_mounted_owner_and_its_transformed_content() {
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  state answer = ""
  action readBox
    let f = frame("badge")
    let m = measure("badge")
    answer = `${round(f.x)},${round(f.y)},${round(f.width)},${round(f.height)}|${m.width},${m.height}`
  view
    main width="100%" height="100%" viewport-fit="cover"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner"
          scroll width=100 height=80 scale=0.5 translate="10% 25%" testId="port"
            column id="badge" width=40 height=20 translate="6px 4px" rotate="90deg" testId="badge"
            column height=240
          button "Read" press=readBox testId="read"
          text answer testId="answer"
"#,
    );
    let mut inputs = host(sample_at(402., 874.).viewport());
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    for (left, top, scroll) in [(0, 106, 0), (84, 47, 24), (0, 106, 24)] {
        let sample = OwnerSample {
            width: 402.,
            height: 874.,
            cover: 0,
            safe_area: SafeAreaInsets {
                top: top as f32,
                left: left as f32,
                ..Default::default()
            },
        };
        assert_eq!(engine.update_owner(owner, Some(sample)), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "badge"), (0., 0., 40., 20.));
        if left == 84 {
            let node = node_id(&mut engine, "port");
            engine.post(exact_engine_api::Event::Scroll {
                node,
                motion: exact_engine_api::ScrollMotion::Offset(scroll as f64),
                position: None,
            });
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
        }
        let node = node_id(&mut engine, "read");
        engine.post(exact_engine_api::Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        // The rotated badge covers (16, -6) to (36, 34) in its parent.
        // The parent halves those distances and moves its origin by (35, 40).
        assert_eq!(
            node_text(&mut engine, &scene, "answer"),
            format!("{},{},10,20|40,20", left + 43, top + 37 - scroll / 2)
        );
    }
}
