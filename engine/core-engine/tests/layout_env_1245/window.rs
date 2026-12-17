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

#[test]
fn geometry_resource_reads_owner_layout_before_scroll_and_transform() {
    let source = r#"
type Rect = { x: number, y: number, width: number, height: number }
type Insets = { top: number, right: number, bottom: number, left: number }
type Observed = { safeArea: Insets?, layoutMargins: Insets?, safeAreaCorners: Insets? }
type Box = { available: bool, generation: number, frame: Rect?, observations: Observed? }
fn safeOf(b: Box) -> Insets? = match b.observations { case some(o) => o.safeArea, case none => none }
fn marginsOf(b: Box) -> Insets? = match b.observations { case some(o) => o.layoutMargins, case none => none }
fn cornersOf(b: Box) -> Insets? = match b.observations { case some(o) => o.safeAreaCorners, case none => none }
fn topOf(o: Insets?) -> number = match o { case some(i) => i.top, case none => -1 }
fn frameOf(b: Box) -> Rect = match b.frame { case some(r) => r, case none => Rect(x=0, y=0, width=0, height=0) }

routes nav
  home "/"
component App
  state visible = true
  action toggle
    visible = !visible
  resource box = exactGeometry("target") as shape Box
  view
    main width="100%" height="100%" viewport-fit="cover"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner"
          if visible
            column id="target" left=7 top=12 position="absolute" width=40 height=20 translate="6px 4px" testId="other"
          column testId="target" height=1
          text `${box.available} ${frameOf(box).x} ${frameOf(box).y} ${frameOf(box).width} ${frameOf(box).height} ${topOf(safeOf(box))}` testId="answer"
          text `${box.generation}` testId="generation"
          text `${topOf(marginsOf(box))} ${topOf(cornersOf(box))}` testId="regions"
          button "Toggle" press=toggle testId="toggle"
"#;
    let plan = compile(source);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let mut previous = 0;
    for (top, cover, expected) in [
        (106., 1, "true 7 12 40 20 94"),
        (47., 1, "true 7 12 40 20 35"),
        (47., 0, "true 7 59 40 20 0"),
    ] {
        let sample = OwnerSample {
            width: 402.,
            height: 874.,
            cover,
            safe_area: insets(top),
        };
        assert_eq!(engine.update_owner(owner, Some(sample)), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "answer"), expected);
        let generation = node_text(&mut engine, &scene, "generation")
            .parse::<u64>()
            .unwrap();
        assert!(generation > previous);
        previous = generation;
        let pass = engine.viewport_layout_pass();
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(engine.viewport_layout_pass(), pass);
    }
    assert_eq!(node_text(&mut engine, &scene, "regions"), "-1 -1");
    for (margin, expected) in [(83., "24 13"), (71., "12 13")] {
        let sample = OwnerSample {
            width: 402.,
            height: 874.,
            cover: 0,
            safe_area: insets(47.),
        };
        let mut regions = LayoutRegions::some([[72., 0., 0., 0.]; 5]);
        regions.edges[1][0] = margin;
        assert_eq!(
            engine.update_controller_regions(owner, sample, None, [16., 16.], regions),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "regions"), expected);
        assert_eq!(
            node_text(&mut engine, &scene, "answer"),
            "true 7 59 40 20 0"
        );
    }
    let node = node_id(&mut engine, "toggle");
    engine.post(exact_engine_api::Event::Press { node });
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "false 0 0 0 0 -1");
}

#[test]
fn geometry_resource_observes_an_unstyled_document_without_a_layout_dependency() {
    let plan = compile(
        r#"
type Insets = { top: number, right: number }
type Observed = { safeArea: Insets? }
type Report = { observations: Observed? }
type Size = { width: number, height: number }
type Box = { size: Size?, generation: number }
fn safeOf(b: Report) -> Insets? = match b.observations { case some(o) => o.safeArea, case none => none }
component App
  view
    WindowProbe()
component WindowProbe
  resource probe = exactGeometry("fixed") as shape Report
  resource extent = exactGeometry("fixed") as shape Box
  derive safe = match safeOf(probe) { case some(i) => `${i.top} ${i.right}`, case none => "absent" }
  derive size = match extent.size { case some(r) => `${r.width} ${r.height}`, case none => "absent" }
  view
    main width="100%" height="100%"
      column id="fixed" position="absolute" top=0 right=0 width=100 height=100
      text safe testId="bands"
      text size testId="size"
      text `${extent.generation}` testId="generation"
"#,
    );
    let viewport = sample_at(402., 874.).viewport();
    let mut engine = CoreEngine::new(&plan, 1, host(viewport)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "size"), "100 100");
    let generation = node_text(&mut engine, &scene, "generation");
    for (top, right) in [(62., 0.), (24.5, 84.), (0., 0.)] {
        let edges = SafeAreaInsets {
            right,
            ..insets(top)
        };
        assert_eq!(
            engine.resize_with_insets(viewport, edges),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            node_text(&mut engine, &scene, "bands"),
            format!("{top} {right}")
        );
        assert_eq!(node_text(&mut engine, &scene, "generation"), generation);
        assert_eq!(engine.resize_with_insets(viewport, edges), Verdict::Idle);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn geometry_resource_bounds_feedback_and_resumes_on_an_independent_change() {
    let plan = compile(
        r#"
type Size = { height: number }
type Box = { size: Size? }
component App
  state growing = true
  resource probe = exactGeometry("growing") as shape Box
  derive last = match probe.size { case some(s) => s.height, case none => 0 }
  action stop
    growing = false
  view
    column
      column id="growing" testId="growing" height=(growing ? last + 1 : 42)
      text `${last}` testId="last"
      button "Stop" press=stop testId="stop"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "last"), "8");
    assert_eq!(node_frame(&mut engine, &scene, "growing").3, 9.);
    assert!(engine.take_revision().unwrap().is_none());
    let node = node_id(&mut engine, "stop");
    engine.post(exact_engine_api::Event::Press { node });
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "last"), "42");
    assert!(engine.take_revision().unwrap().is_none());
}

#[test]
fn geometry_resource_rejects_unguarded_or_unknown_measurements() {
    for fields in [
        "frame: Rect",
        "size: number?",
        "other: number?",
        "observations: Observation?",
    ] {
        let plan = compile(&format!(
            r#"
type Rect = {{ height: number }}
type Observation = {{ safeArea: Rect }}
type Box = {{ available: bool, {fields} }}
component App
  resource probe = exactGeometry("target") as shape Box
  view
    text `${{probe.available}}` id="target"
"#
        ));
        let error = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport()))
            .err()
            .expect("refused");
        assert!(error.contains("resources.geometry-fields"), "{error}");
    }
}
