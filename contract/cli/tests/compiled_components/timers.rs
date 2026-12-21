//! A shared def's tasks run once per mounted instance on the root's clock: each case
//! compares two shared uses with the inline expansion of the same program.

use super::super::*;

/// Text of the views `ids` name, for clock tests.
fn texts<const N: usize>(r: &Runner<StubData>, ids: [&str; N]) -> [Option<String>; N] {
    ids.map(|id| {
        find_by_test_id(r, id)
            .and_then(|v| (r.kernel().node(v).unwrap().props.str(PropId::Text)).map(str::to_owned))
    })
}

/// A shared def's `every` and `after` tasks fire per instance at the times the inline
/// plan fires them: each instance's gate reads its own prop, so they arm at different
/// times. A def timer the engine never arms leaves the shared counts at 0.
#[test]
fn shared_def_timers_fire_per_instance_as_inline_does() {
    let src = r#"component App:
  state on = true
  action flip:
    on = !on
  view:
    column:
      button "flip" press=flip testId="flip"
      Blink(label="a", on=on)
      Blink(label="b", on=!on)
component Blink:
  props:
    label: string
    on: bool
  state n = 0
  state done = false
  action tick:
    n = n + 1
  action land:
    done = true
  task beat when on:
    every(100, tick)
  task once when on:
    after(250, land)
  view:
    text `${label} ${n} ${done}` testId=label
"#;
    let shared = contract::compile_at_tier(src, contract::ComponentTier::Frames).unwrap();
    assert_eq!(shared.component_defs.len(), 1, "Blink is shared");
    assert_eq!(shared.component_def_timers.len(), 1);
    let inline = contract::compile_inline(src).unwrap();
    let mut runs = [
        boot(shared.redecode().unwrap()).unwrap(),
        boot(inline).unwrap(),
    ];
    let mut seen = Vec::new();
    for (at, flip) in [
        (150., false),
        (260., true),
        (420., false),
        (700., true),
        (1000., false),
    ] {
        let mut pair = Vec::new();
        for r in runs.iter_mut() {
            r.advance(at).unwrap();
            if flip {
                let button = find_by_test_id(r, "flip").unwrap();
                r.dispatch(button, Event::Press).unwrap();
            }
            pair.push(texts(r, ["a", "b"]));
        }
        assert_eq!(pair[0], pair[1], "shared and inline differ at {at} ms");
        seen.push(pair.remove(0));
    }
    assert_eq!(
        seen[0],
        [Some("a 1 false".into()), Some("b 0 false".into())]
    );
    assert_eq!(seen[1][0].as_deref(), Some("a 2 true"));
}

/// Two instances of one shared def keep their own clocks: one started by a press fires
/// on its own beat while the other's `after` has already landed, as inline.
#[test]
fn shared_def_timers_keep_each_instance_on_its_own_clock() {
    let src = r#"component App:
  view:
    column:
      Blink(label="a")
      Blink(label="b")
component Blink:
  props:
    label: string
  state n = 0
  state running = false
  state done = false
  action start:
    running = true
  action tick:
    n = n + 1
  action land:
    done = true
  task beat when running:
    every(100, tick)
  task once when running:
    after(250, land)
  view:
    button appearance="none" press=start testId=`${label}-go`:
      text `${label} ${n} ${done}` testId=label
"#;
    let shared = contract::compile_at_tier(src, contract::ComponentTier::Frames).unwrap();
    assert_eq!(shared.component_defs.len(), 1);
    let inline = contract::compile_inline(src).unwrap();
    let mut runs = [
        boot(shared.redecode().unwrap()).unwrap(),
        boot(inline).unwrap(),
    ];
    let mut seen = Vec::new();
    for (at, press) in [(30., Some("a-go")), (160., Some("b-go")), (450., None)] {
        let mut pair = Vec::new();
        for r in runs.iter_mut() {
            r.advance(at).unwrap();
            if let Some(id) = press {
                let button = find_by_test_id(r, id).unwrap();
                r.dispatch(button, Event::Press).unwrap();
            }
            pair.push(texts(r, ["a", "b"]));
        }
        assert_eq!(pair[0], pair[1], "shared and inline differ at {at} ms");
        seen.push(pair.remove(0));
    }
    assert_eq!(seen[2], [Some("a 4 true".into()), Some("b 2 true".into())]);
}

/// Shared and inline runs of `src`, booted at 0 ms.
fn shared_and_inline(src: &str) -> [Runner<StubData>; 2] {
    let shared = contract::compile_at_tier(src, contract::ComponentTier::Frames).unwrap();
    assert_eq!(
        shared.component_def_timers.len(),
        1,
        "the def is shared with its tasks"
    );
    let inline = contract::compile_inline(src).unwrap();
    [
        boot(shared.redecode().unwrap()).unwrap(),
        boot(inline).unwrap(),
    ]
}

/// A late live wake runs each instance's `every` once and skips the beats it missed, as
/// the root's timers do. A separate per-instance schedule ran every missed beat.
#[test]
fn a_late_live_wake_fires_each_shared_instance_once_as_inline_does() {
    use exact_engine_api::{Deadlines, Engine};
    let src = r#"component App:
  view:
    column:
      Beat(label="a")
      Beat(label="b")
component Beat:
  props:
    label: string
  state n = 0
  action tick:
    n = n + 1
  task beat mount:
    every(100, tick)
  view:
    text `${label} ${n}` testId=label
"#;
    let mut seen = Vec::new();
    for mut r in shared_and_inline(src) {
        let now = std::rc::Rc::new(std::cell::Cell::new(0.));
        let clock = now.clone();
        r.engine.live_clock(Box::new(move || clock.get()));
        now.set(450.);
        let arm = r.engine.armed_deadline().expect("an armed wake");
        r.engine.post_deadline(arm, 450.);
        r.engine.run();
        r.advance(450.).unwrap();
        seen.push((texts(&r, ["a", "b"]), r.timer_due_ms()));
    }
    assert_eq!(
        seen[0], seen[1],
        "shared and inline differ after the wake at 450 ms"
    );
    assert_eq!(seen[1].0, [Some("a 1".into()), Some("b 1".into())]);
    assert_eq!(seen[1].1, Some(500.));
}

/// Changing an instance's key re-arms its `after` with the delay the turn reads, and a
/// delay the timer refuses refuses the turn and keeps the deadline, as inline.
#[test]
fn a_shared_instance_rekey_reads_its_delay_inside_the_turn_as_inline_does() {
    let src = r#"component App:
  view:
    column:
      Bell(label="a")
      Bell(label="b")
component Bell:
  props:
    label: string
  state key = 0
  state ms = 100
  state rings = 0
  action ring:
    rings = rings + 1
  action later:
    key = 1
    ms = 250
  action never:
    key = 2
    ms = 0
  task t key=key:
    after(ms, ring)
  view:
    column:
      button "later" press=later testId=`${label}-later`
      button "never" press=never testId=`${label}-never`
      text `${label} ${key} ${rings}` testId=label
"#;
    let mut seen = Vec::new();
    for mut r in shared_and_inline(src) {
        let mut trace = Vec::new();
        for (at, press) in [(30., "a-later"), (60., "a-never")] {
            r.advance(at).unwrap();
            let button = find_by_test_id(&r, press).unwrap();
            let verdict = r.dispatch(button, Event::Press).is_ok();
            trace.push((verdict, r.timer_due_ms(), texts(&r, ["a", "b"])));
        }
        r.advance(300.).unwrap();
        trace.push((true, r.timer_due_ms(), texts(&r, ["a", "b"])));
        seen.push(trace);
    }
    assert_eq!(seen[0], seen[1], "shared and inline differ");
    assert_eq!(seen[1][0].1, Some(100.), "b's first deadline comes first");
    assert!(!seen[1][1].0, "a zero delay refuses the turn");
    assert_eq!(
        seen[1][2].2[0].as_deref(),
        Some("a 1 1"),
        "a rang at 280 ms"
    );
}

#[test]
fn a_definition_cannot_split_its_timers_between_two_ranges() {
    let mut plan = contract::compile(
        r#"component App:
  view:
    column:
      Child()
      Child()
component Child:
  state n = 0
  action tick:
    n = n + 1
  task first mount:
    after(100, tick)
  task second mount:
    after(200, tick)
  view:
    text n.toString()
"#,
    )
    .unwrap();
    let rows = &mut plan.component_def_timers;
    assert_eq!(rows[0].timers.len, 2);
    rows[0].timers.len = 1;
    let mut second = rows[0].clone();
    second.timers.start += 1;
    rows.push(second);
    assert!(plan.validate().is_err());
}

#[test]
fn tasks_without_local_state_reach_the_callers_action() {
    let src = r#"component App:
  state total = 0
  action add:
    total = total + 1
  view:
    column:
      text total.toString()
      Alarm(callback=add)
      Alarm(callback=add)
component Alarm(callback: action()):
  action ring:
    callback()
  task retry mount:
    after(100, ring)
  view:
    text "waiting"
"#;
    let mut runner = boot(contract::compile(src).unwrap()).unwrap();
    runner.advance(100.).unwrap();
    assert_eq!(runner.slot("total"), Some(&Value::Number(2.)));
}
