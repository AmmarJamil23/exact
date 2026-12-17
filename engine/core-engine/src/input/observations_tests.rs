use super::*;
use crate::failure_tests::{Host, Op};

fn mounted(source: &str) -> Host {
    let plan = contract::compile(source).unwrap();
    let mut h = Host::new(&plan);
    let opened = h.apply(&Op::Open("/"));
    assert!(h.apply(&Op::Present).starts_with("taken"), "{opened}");
    h
}

fn target(h: &mut Host, name: &str) -> Target {
    let id = h.node(name);
    Target::new(
        h.scene.header.revision,
        id,
        h.scene.item(id).unwrap().node.generation,
    )
}

fn post(h: &mut Host, target: Target, kind: NativeEvent, value: &str) -> Verdict {
    let event = Event::Native {
        target,
        kind,
        request: 0,
        value: value.into(),
    };
    assert_eq!(h.engine.post(event), Verdict::Queued);
    h.engine.run()
}

fn label(h: &mut Host) -> &str {
    let id = h.node("result");
    &h.scene.row::<exact_scene::Text>(id).unwrap().1
}

#[test]
fn resize_measures_content_and_stops_its_own_relayout() {
    let mut h = mounted(
        r#"component App:
  state size = 100
  state answer = ""
  action measure(key: string, w: number, h: number, rect: DOMRectReadOnly):
    answer = `${key} ${w} ${h} ${rect.left} ${rect.bottom}`
    size = size + 10
  view:
    column:
      view testId="pane" resize=measure("pane") box-sizing="border-box" padding=4 width=size height=50
      text answer testId="result"
"#,
    );
    let first = target(&mut h, "pane");
    let before = h.scene.row::<Site>(first.node).unwrap().0;
    assert_eq!((before.content_width, before.content_height), (92., 42.));
    assert_eq!(
        post(&mut h, first, NativeEvent::Resize, ""),
        Verdict::Accepted
    );
    assert_eq!(
        post(&mut h, first, NativeEvent::Resize, ""),
        Verdict::Dropped
    );
    assert!(h.apply(&Op::Present).starts_with("taken"));
    assert_eq!(label(&mut h), "pane 92 42 4 46");
    let next = target(&mut h, "pane");
    assert_eq!(
        h.scene.row::<Site>(next.node).unwrap().0.content_width,
        102.
    );
    assert_eq!(
        post(&mut h, first, NativeEvent::Resize, ""),
        Verdict::Dropped
    );
    assert_eq!(
        post(&mut h, next, NativeEvent::Resize, ""),
        Verdict::Dropped
    );
    assert!(h.engine.take_revision().unwrap().is_none());
}

#[test]
fn intersection_is_mount_scoped_and_accepts_edge_contact() {
    let mut h = mounted(
        r#"component App:
  state label = ""
  state shown = true
  action toggle:
    shown = !shown
  action see(i: number, e: IntersectionObserverEntry):
    label = e.isIntersecting ? `${i}:${e.intersectionRatio}` : "out"
  view:
    column:
      text label testId="result"
      button "Toggle" press=toggle testId="toggle"
      if shown:
        view width=45 height=20 testId="row" intersect=see(7) intersect-margin="10% 2px -1px"
"#,
    );
    let active = target(&mut h, "row");
    let site = h.scene.row::<Site>(active.node).unwrap().0;
    assert_eq!(site.margin, [10., 2., -1., 2.]);
    assert_eq!(site.margin_percent, 1);
    let mut stale = active;
    stale.generation += 1;
    assert_eq!(
        post(&mut h, stale, NativeEvent::Intersect, "1,1"),
        Verdict::Dropped
    );
    for bad in ["1,NaN", "0,0.25", "1,1.1", "1,-1", "2,0"] {
        assert_eq!(
            post(&mut h, active, NativeEvent::Intersect, bad),
            Verdict::AppRefused
        );
    }
    assert!(h.engine.take_revision().unwrap().is_none());
    for (value, expected) in [("1,0", "7:0"), ("0,0", "out"), ("1,0.25", "7:0.25")] {
        let current = target(&mut h, "row");
        assert_eq!(
            post(&mut h, current, NativeEvent::Intersect, value),
            Verdict::Accepted
        );
        assert!(h.apply(&Op::Present).starts_with("taken"));
        assert_eq!(label(&mut h), expected);
    }
    let old = target(&mut h, "row");
    for _ in 0..2 {
        h.apply(&Op::Press("toggle"));
        assert!(h.apply(&Op::Present).starts_with("taken"));
        assert_eq!(
            post(&mut h, old, NativeEvent::Intersect, "0,0"),
            Verdict::Dropped
        );
    }
    assert_eq!(label(&mut h), "7:0.25");
}

#[test]
fn list_observations_follow_only_the_mounted_window() {
    let mut h = mounted(
        r#"component App:
  state label = ""
  action see(i: number, e: IntersectionObserverEntry):
    label = `${i}:${e.isIntersecting}`
  view:
    column width="100%" height="100%":
      text label testId="result"
      list virtualized=true flex=1 min-height=0 width="100%" estimated-item-height=36 testId="rows":
        for i in range(1000) key=i:
          row height=36 intersect=see(i):
            text `Row ${i}`
"#,
    );
    let mounted = |h: &Host| {
        h.scene
            .rows::<Site>()
            .values()
            .filter(|(s, _)| s.intersect != 0)
            .map(|(s, _)| {
                Target::new(
                    h.scene.header.revision,
                    s.node,
                    h.scene.item(s.node).unwrap().node.generation,
                )
            })
            .collect::<Vec<_>>()
    };
    let initial = mounted(&h);
    assert!((1..100).contains(&initial.len()), "{}", initial.len());
    h.apply(&Op::Scroll("rows"));
    assert!(h.apply(&Op::Present).starts_with("taken"));
    let current = mounted(&h);
    assert!((1..100).contains(&current.len()), "{}", current.len());
    let mut stale = initial[0];
    stale.revision = h.scene.header.revision;
    assert_eq!(
        post(&mut h, stale, NativeEvent::Intersect, "1,1"),
        Verdict::Dropped
    );
    assert_eq!(
        post(&mut h, current[0], NativeEvent::Intersect, "1,1"),
        Verdict::Accepted
    );
}

#[test]
fn window_resize_updates_only_the_session_with_new_layout() {
    let source = r#"component App:
  state value = 0
  action split(w: number, h: number):
    value = w
  view:
    row width="100%":
      view width="50%" height=40 testId="pane" resize=split
      text `${value}` testId="result"
"#;
    let mut a = mounted(source);
    let mut b = mounted(source);
    a.apply(&Op::Resize(480.));
    assert!(a.apply(&Op::Present).starts_with("taken"));
    for (h, expected) in [(&mut a, "240"), (&mut b, "160")] {
        let pane = target(h, "pane");
        assert_eq!(post(h, pane, NativeEvent::Resize, ""), Verdict::Accepted);
        assert!(h.apply(&Op::Present).starts_with("taken"));
        assert_eq!(label(h), expected);
    }
}
