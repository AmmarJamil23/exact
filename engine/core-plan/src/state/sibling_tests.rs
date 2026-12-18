//! Compare each turn to the same session with reuse disabled before the turn.
//! Both sessions acknowledge each delta so a later turn can recycle slots.
use super::*;

const FRAMES: crate::Links = crate::Links {
    property_mask: crate::DYNAMIC.property_mask | crate::COMPONENTS,
    ..crate::DYNAMIC
};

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
    let region = full.state.as_mut().unwrap().region.as_mut().unwrap();
    region.reads.invalidate();
    if let Some((kept, _)) = &mut region.rows {
        // A sole keyed subject can bypass the forest via a row patch.
        // Make the control rebuild the occurrences on every affected turn.
        kept.fns.turn = |_, _, _, _, _, _, _, _, _| Ok(None);
    }
}

/// The control visits every node. Check the difference as well as the encoded
/// delta so a full render on both sides cannot pass as reuse.
fn saved_nodes(sessions: &mut [Session; 2], mut turn: impl FnMut(&mut Session)) -> usize {
    let [fast, full] = sessions.each_mut().map(|s| {
        let before = s.state.as_ref().unwrap().evaluations;
        turn(s);
        s.state.as_ref().unwrap().evaluations - before
    });
    compare(sessions);
    full - fast
}

fn action(sessions: &mut [Session; 2], id: u32) -> usize {
    saved_nodes(sessions, |s| s.action(ActionsId(id), &[]).unwrap())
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
    let mut sessions = pair(&p, FRAMES);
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

#[test]
fn an_ask_revisits_its_value_reader_even_before_the_reply() {
    let p = contract::compile(
        r#"component App:
  state open = false
  resource reply = read(open) as shape number
  resource other = read(false) as shape number
  action toggle:
    open = !open
  view:
    column:
      if open:
        text "drawer"
      text `answer ${reply}`
      for n in range(3) key=n:
        text `other ${n} ${other}`
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    for s in &mut sessions {
        assert_eq!(s.take_calls().len(), 2);
    }
    for n in 1..=3 {
        let skipped = action(&mut sessions, 0);
        assert_eq!(skipped, 3);
        let [a, b] = sessions.each_mut().map(|s| {
            let [call] = s.take_calls().try_into().ok().expect("one ask");
            call
        });
        assert_eq!(a.call.args, b.call.args);
        for (s, call) in sessions.iter_mut().zip([a, b]) {
            s.settle_work(call.capability, Some(Value::Number(n as f64)))
                .unwrap();
        }
        compare(&mut sessions);
    }
}

#[test]
fn a_page_question_revisits_both_the_projection_and_the_keyed_subject() {
    const LINKS: crate::Links = crate::Links {
        property_mask: crate::DYNAMIC.property_mask | crate::PAGINATED,
        data: Some(&crate::SOURCES.with_pages()),
        fetches: Some(exact_core_fetch::with_pages(
            exact_core_fetch::FAILURE_RECORDS,
        )),
        ..crate::DYNAMIC
    };
    let source = r#"type Page = {
  items: number[64],
  after: number?,
}
component App:
  state open = false
  resource feed = read(cursor)
    pages cursor: number
    next page => page.after
    limit 10
    as shape Page
  derive rows = feed.map(page => page.items).flat()
  action advance:
    open = !open
    more feed
  view:
    column:
      for i in rows key=i:
        text `${i}` testId=`item-${i}`
"#;
    for sole in [false, true] {
        let siblings = if sole {
            ""
        } else {
            r#"      if open:
        text "drawer"
      text `count ${rows.length}` testId="count"
      for n in range(3) key=n:
        text `other ${n}`
"#
        };
        let p = contract::compile(&format!("{source}{siblings}")).unwrap();
        let mut sessions = pair(&p, LINKS);
        let state = sessions[0].state.as_ref().unwrap();
        assert_eq!(state.region.as_ref().unwrap().rows.is_some(), sole);
        assert!(matches!(
            state.derives[0].unwrap().alias,
            Some(Alias::Projection(_))
        ));
        for n in 1..=3 {
            if n > 1 {
                assert_eq!(action(&mut sessions, 0), if sole { 0 } else { 3 });
            }
            let skipped = saved_nodes(&mut sessions, |s| {
                let [call] = s.take_calls().try_into().ok().expect("one page");
                let item = Value::Number(n as f64);
                let page = Value::record(vec![Value::list(vec![item.clone()]), Value::some(item)]);
                s.settle_work(call.capability, Some(page)).unwrap();
                assert!(s.target(&format!("item-{n}")).is_some());
            });
            // On the second landing the open drawer is also retained.
            assert_eq!(skipped, if sole { n - 1 } else { 3 + usize::from(n == 2) });
        }
    }
}

#[test]
fn indexed_member_answers_revisit_only_the_family_and_its_rows() {
    let source = r#"component App:
  state keys = [1, 2, 1]
  resource answers = read(id) for id in keys as shape number
  action reorder:
    keys = [2, 1]
  view:
    column:
      for answer, i in answers key=i:
        text `${answer}`
"#;
    for sole in [false, true] {
        let siblings = if sole {
            ""
        } else {
            r#"      for n in range(3) key=n:
        text `other ${n}`
"#
        };
        let p = contract::compile(&format!("{source}{siblings}")).unwrap();
        let mut sessions = pair(&p, crate::DYNAMIC);
        let mut work = sessions.each_mut().map(Session::take_calls);
        for (n, untouched) in [(7., 2), (8., 1)] {
            let mut calls = work.iter_mut().map(|calls| calls.pop().unwrap());
            let skipped = saved_nodes(&mut sessions, |s| {
                s.settle_work(calls.next().unwrap().capability, Some(Value::Number(n)))
                    .unwrap();
            });
            assert_eq!(skipped, if sole { untouched } else { 3 });
        }
        let saved = action(&mut sessions, 0);
        if !sole {
            assert_eq!(saved, 3);
        }
    }
}

#[test]
fn a_local_write_follows_the_frame_address_even_when_uses_share_a_slot() {
    let p = contract::compile_at_tier(
        r#"component App:
  state open = false
  resource reply = read(open) as shape number
  view:
    column:
      column:
        Counter(label="first")
      for name in ["key:/0"] key=name:
        Counter(label=name)
      if open:
        text `drawer ${reply}`
      for n in range(3) key=n:
        text `other ${n}`
component Counter(label: string):
  state count = 0
  action hit:
    count = count + 1
  view:
    button press=hit testId=label:
      text `${label} ${count}`
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    let mut sessions = pair(&p, FRAMES);
    assert_eq!(p.component_defs.len(), 1);
    let open = SlotsId(
        p.slots
            .iter()
            .position(|slot| p.str(slot.name) == "open")
            .unwrap() as u32,
    );
    for s in &mut sessions {
        assert_eq!(s.take_calls().len(), 1);
    }
    for (label, toggle) in [
        ("first", None),
        ("key:/0", Some(true)),
        ("first", Some(false)),
        ("key:/0", None),
    ] {
        let skipped = saved_nodes(&mut sessions, |s| {
            if let Some(value) = toggle {
                s.set_slots_direct(&[(open, Value::Bool(value))]);
            }
            let target = s.target(label).unwrap();
            s.dispatch(target, EventKind::Press, None).unwrap();
            assert_eq!(s.take_calls().len(), usize::from(toggle.is_some()));
        });
        assert_eq!(skipped, if label == "first" { 5 } else { 6 });
    }
}

#[test]
fn a_hidden_local_is_committed_for_the_next_handler() {
    let p = contract::compile_at_tier(
        r#"component App:
  view:
    column:
      Counter(label="left")
      Counter(label="right")
component Counter(label: string):
  state count = 0
  state shown = false
  action hit:
    count = count + 1
  action reveal:
    shown = true
  view:
    column:
      button press=hit testId=label:
        text "add"
      button press=reveal testId=`show-${label}`:
        text "show"
      if shown:
        text `${count}` testId=`count-${label}`
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    let mut sessions = pair(&p, FRAMES);
    assert_eq!(p.component_defs.len(), 1);
    for id in ["left", "right", "left", "show-left", "show-right"] {
        let skipped = saved_nodes(&mut sessions, |s| {
            let target = s.target(id).unwrap();
            s.dispatch(target, EventKind::Press, None).unwrap();
        });
        assert_eq!(skipped, 5 + usize::from(id == "show-right"));
    }
    let s = &sessions[0];
    for (id, count) in [("count-left", "2"), ("count-right", "1")] {
        assert_eq!(s.reader().get(s.target(id).unwrap()).unwrap().text, count);
    }
}
