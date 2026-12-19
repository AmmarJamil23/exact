use exact_core_engine::CoreEngine;
use exact_engine_api::{Acknowledgement, Engine, Event, ScrollMotion, Verdict, Viewport};

fn host(viewport: Viewport) -> exact_core_engine::HostInputs {
    struct Grid;
    impl exact_engine_api::StyledPlatform for Grid {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> exact_engine_api::Metrics {
            let width = match r.width {
                exact_scene::text::AxisOffer::Definite(w) => w,
                exact_scene::text::AxisOffer::MinContent => 0.,
                exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
            };
            let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
            let size = r.runs[0].style.font_size;
            let advance = size / 2.;
            let wrap = ((width / advance).floor() as usize).max(1);
            let (mut widest, mut lines) = (0, 0);
            for line in text.split('\n') {
                let n = line.chars().count();
                widest = widest.max(n.min(wrap));
                lines += n.max(1).div_ceil(wrap);
            }
            exact_engine_api::Metrics::new(
                (advance * widest as f32).min(width),
                size * lines as f32,
                size - size / 4.,
            )
        }
    }
    exact_core_engine::HostInputs {
        viewport,
        platform: Box::new(Grid),
        column: exact_kernel_style::style::metrics::Column::Web,
    }
}

#[test]
fn covered_pending_scroll_and_live_time_staging_stay_exact_across_turns() {
    let source = r#"
routes nav:
  home "/"
  detail "/detail"
component App:
  state count = 0
  state show_extra = false
  action bump:
    count = count + 1
  action toggle:
    show_extra = !show_extra
  view:
    column navigationBack="back":
      button "Bump" testId="bump" press=bump
      button "Toggle" testId="toggle" press=toggle
      text `${count}`
      time datetime=-120000 format="relative"
      time datetime=-30000 format="timer"
      if show_extra:
        column navigationKey="1" height=20:
          text "extra"
      scroll height=200:
        column:
          column navigationKey="1" height=120:
            text "row 1"
          column navigationKey="2" height=120:
            text "row 2"
          column navigationKey="3" height=120:
            text "row 3"
"#;
    let plan = contract::compile(source).unwrap();
    let vp = Viewport {
        width: 320.,
        height: 480.,
        font: 16.,
    };
    let mut engine = CoreEngine::new(plan, 1, host(vp)).unwrap();
    engine.open("/").unwrap();
    let initial = engine.take_revision().unwrap().expect("initial");
    engine.acknowledge(Acknowledgement::new(
        initial.header.session,
        initial.header.revision,
        initial.header.generation,
    ));
    let buttons: Vec<u32> = initial
        .nodes
        .iter()
        .filter(|n| (n.flags & exact_scene::flag::PRESSABLE) != 0)
        .map(|n| n.node)
        .collect();
    let bump = buttons[0];
    let toggle = buttons[1];
    let scroller = initial
        .nodes
        .iter()
        .find(|n| (n.flags & exact_scene::flag::SCROLLS) != 0)
        .unwrap()
        .node;

    // 1) Pending text-only delta (empty parents) followed by scroll.
    assert_eq!(engine.post(Event::Press { node: bump }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(
        engine.post(Event::Scroll {
            node: scroller,
            motion: ScrollMotion::Offset(24.),
            position: None,
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let rev1 = engine.take_revision().unwrap().expect("rev1");
    engine.acknowledge(Acknowledgement::new(
        rev1.header.session,
        rev1.header.revision,
        rev1.header.generation,
    ));

    // 2) Pending structural delta with duplicate navigationKey="1" (non-empty parents) followed by scroll.
    assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(
        engine.post(Event::Scroll {
            node: scroller,
            motion: ScrollMotion::Offset(48.),
            position: None,
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let rev2 = engine.take_revision().unwrap().expect("rev2");
    assert!(rev2.header.revision > rev1.header.revision);
}
