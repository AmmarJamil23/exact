use super::*;
use NativeEvent::{HistorySwipe, Wheel};

#[test]
fn history_steps_once_after_reporting_and_rechecks_the_presented_visit() {
    use crate::failure_tests::{Host, Op};
    use exact_engine_api::{Engine, Event};
    let source = r#"routes nav:
  home "/"
  page "/page"
  other "/other"
component App:
  state count = 0
  state ways = "back forward"
  action navigate(url: string):
    nav = go(nav, url)
  action swipe(e: HistorySwipeEvent):
    if e.phase == "ended":
      count = count + 1
  action turn(e: WheelEvent):
    if e.momentum && e.phase == "changed":
      ways = "none"
  view:
    main navigationKey="root" navigationHistory=ways navigate=navigate historyswipe=swipe wheel=turn testId="root":
      text `${count} ${ways}`
"#;
    let plan = contract::compile(source).unwrap();
    let mut host = Host::new(&plan);
    host.engine.open("/").unwrap();
    host.apply(&Op::Present);
    let root = host.node("root");
    let offer = |h: &Host| h.scene.row::<exact_scene::PointerTarget>(root).unwrap().0;
    assert_eq!(offer(&host).history, 0);
    let mut writes = vec![];
    for page in ["/page", "/other"] {
        assert_eq!(host.engine.go(page, &mut writes), Verdict::Accepted);
        host.apply(&Op::Present);
    }
    let post = |h: &mut Host, kind, value: &str| {
        let target = Target::new(
            h.scene.header.revision,
            root,
            h.scene.item(root).unwrap().node.generation,
        );
        let request = offer(h).history_visit;
        assert_eq!(
            h.engine.post(Event::Native {
                target,
                kind,
                request,
                value: value.into()
            }),
            Verdict::Queued
        );
        h.engine.run()
    };
    assert_eq!(offer(&host).history, BACK);
    for phase in ["began", "cancelled", "began", "changed", "ended"] {
        assert_eq!(
            post(&mut host, HistorySwipe, &format!("8,9,0.3,{phase},back")),
            Verdict::Accepted
        );
    }
    assert_eq!(host.engine.url(), "/page");
    assert_eq!(
        post(&mut host, HistorySwipe, "8,9,0.3,ended,back"),
        Verdict::Dropped
    );
    host.apply(&Op::Present);
    assert_eq!(offer(&host).history, BACK | FORWARD);
    for phase in ["began", "ended"] {
        assert_eq!(
            post(&mut host, HistorySwipe, &format!("8,9,0.3,{phase},forward")),
            Verdict::Accepted
        );
    }
    assert_eq!(host.engine.url(), "/other");
    host.apply(&Op::Present);
    assert_eq!(offer(&host).history, BACK);
    assert_eq!(
        post(&mut host, Wheel, "1,2,3,4,0,0,changed,1"),
        Verdict::Accepted
    );
    host.apply(&Op::Present);
    assert_eq!(offer(&host).history, 0);
    assert_eq!(
        post(&mut host, HistorySwipe, "8,9,0,began,back"),
        Verdict::Dropped
    );
}

#[test]
fn nearest_forward_survives_replacement_but_not_a_new_branch_or_tab() {
    let stack = |ids: &[u64]| History {
        stack: ids.iter().map(|&id| (id, format!("/{id}"))).collect(),
        ahead: vec![],
        active: None,
    };
    let mut popped = stack(&[1]);
    popped.follow(stack(&[1, 2, 3]));
    assert_eq!(popped.ahead, ["/3", "/2"]);
    let mut replaced = stack(&[1]);
    replaced.stack[0].1 = "/new".into();
    replaced.follow(popped);
    let mut forward = stack(&[1, 2]);
    forward.follow(replaced);
    assert_eq!(forward.ahead, ["/3"]);
    for ids in [&[1, 2, 4][..], &[5][..]] {
        let mut next = stack(ids);
        let mut before = stack(&[1, 2]);
        before.ahead = forward.ahead.clone();
        next.follow(before);
        assert!(next.ahead.is_empty());
    }
}

#[test]
fn wheel_preserves_phases_units_modifiers_and_momentum() {
    for phase in ["began", "changed", "ended", "cancelled"] {
        for momentum in [0, 1] {
            assert_eq!(
                parse(Wheel, &format!("1,2,-3.5,4,0,9,{phase},{momentum}")),
                Some((
                    EventKind::Wheel,
                    vec![Value::record(vec![
                        Value::Number(1.),
                        Value::Number(2.),
                        Value::Number(-3.5),
                        Value::Number(4.),
                        Value::Number(0.),
                        Value::Bool(true),
                        Value::Bool(false),
                        Value::Bool(false),
                        Value::Bool(true),
                        Value::str(phase),
                        Value::Bool(momentum == 1),
                    ])]
                ))
            );
        }
    }
    assert!(parse(Wheel, "1,2,0,-1,1,0,changed,0").is_some());
    assert_eq!(
        parse(HistorySwipe, "8,9,0.25,ended,forward"),
        Some((
            EventKind::Historyswipe,
            vec![Value::record(vec![
                Value::str("ended"),
                Value::str("forward"),
                Value::Number(0.25),
                Value::Number(8.),
                Value::Number(9.)
            ])]
        ))
    );
}

#[test]
fn rejects_invalid_samples_before_action_dispatch() {
    for (kind, value) in [
        (Wheel, "1,2,NaN,4,0,0,changed,0"),
        (Wheel, "1,2,3,4,0,16,changed,0"),
        (Wheel, "1,2,3,4,0,0,unknown,0"),
        (Wheel, "1,2,3,4,0,0,ended,2"),
        (Wheel, "1,2,3,4,2,0,changed,0"),
        (HistorySwipe, "0,0,1.1,ended,back"),
        (HistorySwipe, "0,0,1e90,cancelled,back"),
        (HistorySwipe, "0,0,0,began,left"),
        (HistorySwipe, "0,0,0,ended,back,back"),
    ] {
        assert!(parse(kind, value).is_none(), "{value}");
    }
}
