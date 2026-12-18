//! LLP 1075.003 §9.10 (#2508): opacity transitions and keyframes inside
//! `<header>` stay engine-sampled so the platform navigation bar's title view
//! mirrors them, and `"opacity"` is recorded in `written` so a plain heading
//! promotes cleanly before its first frame.
use super::*;
use exact_kernel::MonospaceMeasurer;
use exact_runner::Event;

fn node_id(host: &Host<()>, name: &str) -> u32 {
    let k = host.runner.kernel();
    let key = k.find_by_test_id(name)[0];
    k.node_by_key(key).unwrap().id
}

#[test]
fn header_opacity_is_marked_written_and_stays_sampled_for_transitions_and_keyframes() {
    let app = r#"keyframes fadeIn
  from opacity=0
  to opacity=1
component App
  state show = false
  state play = false
  action reveal
    show = not show
  action animate
    play = not play
  view
    column width=390 height=844
      header testId="hdr"
        text "Title" role="heading" aria-level=2 testId="title" opacity=(show ? 1 : 0) transition="opacity 200ms linear"
        box testId="wrap" animation=(play ? "fadeIn 200ms linear" : "none")
          text "Sub"
      button press=reveal testId="reveal"
        text "Reveal"
      button press=animate testId="animate"
        text "Animate"
"#;
    let plan = contract::compile(app).unwrap().encode();
    let (mut host, boot_batch) = Host::boot(
        &plan,
        (),
        Box::new(MonospaceMeasurer::default()),
        390.0,
        844.0,
    )
    .unwrap();
    host.svg.box_motion = true;
    host.svg.live_filters = true;

    let title = node_id(&host, "title");
    let wrap = node_id(&host, "wrap");

    // Initial boot batch must record "opacity" in `written` on the heading so
    // iOS promotes it into `HeaderTitleView` on mount without flicker.
    let boot: serde_json::Value = serde_json::from_str(&boot_batch).unwrap();
    let wrote_opacity = boot["ops"].as_array().unwrap().iter().any(|op| {
        op["id"] == title
            && op["style"]["written"]
                .as_array()
                .is_some_and(|w| w.iter().any(|s| s == "opacity"))
    });
    assert!(
        wrote_opacity,
        "expected written:[\"opacity\"] on title: {boot_batch}"
    );

    // Opacity transition on the heading inside <header> must stay engine-sampled
    // (not lowered to Core Animation) and emit `.present` opacity ops.
    let _ = host.dispatch_at(node_id(&host, "reveal"), Event::Press, 0.0);
    let title_node =
        exact_kernel::motion::motion_node(host.runner.kernel().node(title).unwrap().key);
    assert!(
        !host.engine.is_played(title_node, Property::Opacity),
        "header heading opacity transition must not lower to Core Animation"
    );
    let mid = host.tick(100.0);
    let mid_json: serde_json::Value = serde_json::from_str(&mid).unwrap();
    let mid_op = mid_json["ops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|op| op["op"] == "present" && op["id"] == title && op["property"] == "opacity")
        .unwrap_or_else(|| panic!("expected sampled opacity present op at 100ms: {mid}"));
    let x = mid_op["x"].as_f64().unwrap();
    assert!(
        x > 0.2 && x < 0.8,
        "expected mid-transition opacity ~0.5, got {x}"
    );

    // Opacity keyframes on a wrapper inside <header> must also stay engine-sampled.
    let _ = host.dispatch_at(node_id(&host, "animate"), Event::Press, 250.0);
    let wrap_node = exact_kernel::motion::motion_node(host.runner.kernel().node(wrap).unwrap().key);
    assert!(
        host.engine.node_sampled(wrap_node),
        "header wrapper opacity keyframes must stay engine-sampled"
    );
}
