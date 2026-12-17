//! Compare each turn to the same session with reuse disabled before the turn.
//! Both sessions acknowledge each delta so a later turn can recycle slots.
use super::*;

fn pair(p: &Plan, links: crate::Links) -> [Session; 2] {
    let mut sessions =
        core::array::from_fn(|_| boot_selected(p, 1, Default::default(), "/", 0., links).unwrap());
    compare(&mut sessions);
    sessions
}

fn compare([fast, full]: &mut [Session; 2]) {
    let (a, b) = (fast.reader(), full.reader());
    assert_eq!(a.len(), b.len());
    for i in 0..a.len() {
        let node = a.node_at(i).unwrap();
        assert_eq!(Some(&node), b.node_at(i).as_ref());
        let (x, y) = (a.child_order(node.id), b.child_order(node.id));
        assert_eq!(x.len(), y.len());
        for j in 0..x.len() {
            assert_eq!(x.get(j), y.get(j));
        }
    }
    assert_eq!(fast.journal(), full.journal());
    #[cfg(debug_assertions)]
    assert_eq!(fast.retained(), full.retained());
    let take = |s: &mut Session| {
        s.take_revision().map(|r| {
            s.acknowledge(r.epoch).unwrap();
            (r.base, r.epoch, r.delta.encode().unwrap())
        })
    };
    assert_eq!(take(fast), take(full));
    full.state
        .as_mut()
        .unwrap()
        .region
        .as_mut()
        .unwrap()
        .reads
        .invalidate();
}

fn action(sessions: &mut [Session; 2], id: u32) {
    for s in &mut *sessions {
        s.action(ActionsId(id), &[]).unwrap();
    }
    compare(sessions);
}

#[test]
fn a_toggle_skips_the_nested_list_but_its_own_reads_still_wake_it() {
    let p = contract::compile(
        r#"component App:
  state open = false
  state selected = some("A")
  state values = [1, 2, 3]
  state muted = false
  state name = "start"
  derive shared = `value ${name}`
  action toggle:
    open = !open
  action choose:
    selected = some("B")
  action move:
    values = [3, 1, 4, 2]
  action mute:
    muted = !muted
  action rename:
    name = "next"
  action clear:
    selected = none
  view:
    view:
      if open:
        text shared testId="drawer"
      match selected:
        some(label):
          column inert=muted:
            for value, index in values key=value:
              if value > 0:
                button press=toggle testId=`button-${value}` tabindex=(muted ? -1 : 0):
                  text `${label} ${shared} ${index}`
        none:
          text "empty"
      if muted:
        text shared
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    let before = sessions
        .each_ref()
        .map(|s| s.state.as_ref().unwrap().evaluations);
    action(&mut sessions, 0);
    let [fast, full] =
        core::array::from_fn(|i| sessions[i].state.as_ref().unwrap().evaluations - before[i]);
    assert_eq!(fast, 1);
    assert_eq!(full, 8, "the control must visit the entire nested list");
    for id in [1, 2, 3, 4, 0, 3, 5, 0, 1, 0].into_iter().chain([0; 24]) {
        action(&mut sessions, id);
    }
    for s in &mut sessions {
        let target = s.target("button-3").unwrap();
        s.dispatch(target, EventKind::Press, None).unwrap();
    }
    compare(&mut sessions);
}

#[test]
fn captured_props_and_local_slots_survive_only_while_their_arm_is_mounted() {
    let p = contract::compile_at_tier(
        r#"component App:
  state open = false
  state visible = true
  state title = "first"
  action toggle:
    open = !open
  action hide:
    visible = !visible
  action rename:
    title = "second"
  view:
    view:
      if open:
        text "open"
      if visible:
        Counter(title=title)
      Counter(title="other")
component Counter(title: string):
  state count = 0
  action hit:
    count = count + 1
  view:
    button press=hit testId=title:
      text `${title} ${count}`
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert!(!p.component_defs.is_empty());
    let mut sessions = pair(
        &p,
        crate::Links {
            property_mask: crate::DYNAMIC.property_mask | crate::COMPONENTS,
            ..crate::DYNAMIC
        },
    );
    for id in [0, 2, 0, 1, 0, 1, 0] {
        action(&mut sessions, id);
        for s in &mut sessions {
            if let Some(target) = s.target("second").or_else(|| s.target("first")) {
                s.dispatch(target, EventKind::Press, None).unwrap();
            }
        }
        compare(&mut sessions);
    }
}

#[test]
fn a_newly_waiting_panel_reads_the_retained_tab_selection() {
    let p = contract::compile(
        r#"component App:
  state open = false
  state shown = false
  action toggle:
    open = !open
  action reveal:
    shown = !shown
  view:
    main navigationKey="none" navigationBack="back" position="relative":
      if open:
        text "drawer"
      row role="tablist":
        button role="tab" aria-selected=true aria-controls="panel" press=toggle:
          text "choose"
      if shown:
        column position="static" role="tabpanel" id="panel":
          column navigationKey="none":
            text "contents" testId="inside"
"#,
    )
    .unwrap();
    let mut sessions = pair(
        &p,
        crate::Links {
            regions: Some(crate::TAB_REGIONS),
            columns: Some(&crate::TAB_COLUMNS),
            ..crate::DYNAMIC
        },
    );
    for id in [0, 1, 0, 0, 0] {
        action(&mut sessions, id);
    }
    assert!(sessions[0].target("inside").is_some());
    for id in [1, 0, 1, 0] {
        action(&mut sessions, id);
    }
}

#[test]
fn a_refused_turn_keeps_the_prior_reads_and_handler_addresses() {
    let p = contract::compile(
        r#"component App:
  state open = false
  state divisor = 1
  action toggle:
    open = !open
  action fail:
    divisor = 0
  view:
    column:
      if open:
        button press=toggle testId="dismiss":
          text "close"
      for i in [1, 2] key=(i / divisor):
        text `${i}`
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    action(&mut sessions, 0);
    let errors = sessions
        .each_mut()
        .map(|s| format!("{:?}", s.action(ActionsId(1), &[]).unwrap_err()));
    assert_eq!(errors[0], errors[1]);
    assert!(errors[0].contains("NonFiniteKey"));
    compare(&mut sessions);
    for s in &mut sessions {
        let result = s.action_with(ActionsId(0), &[], |_, _| Err(CoreFault::BudgetExceeded));
        assert!(matches!(result, Err(ActionError::Core(_))));
    }
    compare(&mut sessions);
    for s in &mut sessions {
        let target = s.target("dismiss").unwrap();
        s.dispatch(target, EventKind::Press, None).unwrap();
    }
    compare(&mut sessions);
}

#[test]
fn a_resource_reply_wakes_a_list_after_repeated_skips() {
    let p = contract::compile(
        r#"type Row = {
  id: number,
  title: string,
}
source rows() as shape Row[]:
  url "https://rows.example/rows"
component App:
  resource list = rows() as shape Row[] else empty()
  state open = false
  action toggle:
    open = !open
  action again:
    refresh list
  view:
    column:
      if open:
        text "drawer"
      for item in list key=item.id:
        text item.title testId="row"
"#,
    )
    .unwrap();
    let mut sessions = pair(
        &p,
        crate::Links {
            fetches: Some(exact_core_fetch::FETCHES),
            ..crate::DYNAMIC
        },
    );
    for title in ["first", "next"] {
        if title == "next" {
            action(&mut sessions, 1);
        }
        for s in &mut sessions {
            let cap = s.take_http().pop().unwrap().capability;
            let body = format!(r#"[{{"id":1,"title":"{title}"}}]"#);
            let value = s.decode_http(cap, body.as_bytes());
            s.settle_answer(cap, value).unwrap();
            assert_eq!(
                s.reader().get(s.target("row").unwrap()).unwrap().text,
                title
            );
        }
        compare(&mut sessions);
        action(&mut sessions, 0);
        action(&mut sessions, 0);
    }
}

#[test]
fn edits_on_both_sides_of_a_retained_range_use_absolute_positions() {
    let p = contract::compile(
        r#"component App:
  state open = false
  state items = [1, 2, 1]
  action toggle:
    open = !open
  action reorder:
    items = [2, 1, 3, 1]
    open = !open
  view:
    column:
      if open:
        text "before"
      for n in range(256) key=n:
        text `${n}`
      for item, i in items key=item:
        text `${i} ${item}`
      if open:
        text "after"
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    #[cfg(debug_assertions)]
    let before = sessions
        .each_ref()
        .map(|s| s.core().table_work().read().keys_compared);
    action(&mut sessions, 0);
    #[cfg(debug_assertions)]
    {
        let [fast, full] = core::array::from_fn(|i| {
            sessions[i].core().table_work().read().keys_compared - before[i]
        });
        assert!(fast < 10, "{fast}");
        assert!(full >= 256, "{full}");
    }
    for id in [1, 0, 0, 1, 0] {
        action(&mut sessions, id);
    }
}
