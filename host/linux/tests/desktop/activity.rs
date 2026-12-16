use super::*;

fn fixture() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/trials/gtk/departure"))
}

#[test]
fn seeded_activity_refuses_push_and_unsupported_sends_before_linking() {
    let app = load(fixture()).unwrap();
    assert_eq!(app.placement.plan.activity_slots.len(), 8);
    let staging = tempfile::tempdir().unwrap();
    let copy = |file: &str, from: &str, to: &str| {
        let content = std::fs::read_to_string(fixture().join(file)).unwrap();
        std::fs::write(staging.path().join(file), content.replace(from, to)).unwrap();
    };
    copy("activities.contract", "", "");
    copy("app.contract", "", "");
    copy("app.json", "\"title\":", "\"push\": true, \"title\":");
    assert!(load(staging.path()).is_err(), "push needs a remote service");
    copy("app.json", "", "");
    copy("app.contract", "\"immediate\"", "\"default\"");
    assert!(
        load(staging.path()).is_err(),
        "delayed dismissal has no presenter"
    );
    copy("app.contract", "\"departure\"", "\"another-kind\"");
    assert!(load(staging.path()).is_err(), "the kind is undeclared");
    copy("app.contract", "token: string?", "token: number");
    assert!(
        load(staging.path()).is_err(),
        "the activity record is malformed"
    );
    copy("app.contract", "", "");
    copy(
        "activities.contract",
        "text `${station} to ${destination}`",
        r#"image "symbol:sf/tram.fill" aria-label="Train""#,
    );
    assert!(
        load(staging.path()).is_err(),
        "the companion cannot display that image"
    );
}

#[test]
fn seeded_activity_uses_sent_state_and_only_the_named_placement() {
    let entry = load(fixture()).unwrap().placement;
    let state = Value::record(vec![
        Value::str("Palo Alto"),
        Value::str("San Jose"),
        Value::Number(55.),
        Value::Number(300_000.),
        Value::str("Boarding"),
    ]);
    let render = Render::new(&entry, &state, None).unwrap();
    let labels = render
        .rows()
        .unwrap()
        .into_iter()
        .map(|r| r.text)
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        ["Palo Alto to San Jose", "Train 55 · Boarding", "05:00"]
    );
    assert!(Render::new(&entry, &Value::Unit, None).is_err());
}

struct NoQueries;
impl crate::Calls for NoQueries {
    fn call(&mut self, name: &str, _: &[Value], _: Answer) {
        panic!("activity command reached the query worker: {name}");
    }
}
type Board = crate::Host<NoQueries>;

fn service(host: &mut Board) -> &mut Service {
    host.activities.as_deref_mut().unwrap()
}

fn session() -> (Board, Inbox) {
    open(load(fixture()).unwrap())
}

fn open(local: Local) -> (Board, Inbox) {
    open_with(local, NoQueries)
}

fn open_with<C: crate::Calls>(
    Local {
        plan, placement, ..
    }: Local,
    calls: C,
) -> (crate::Host<C>, Inbox) {
    let (output, inbox) = futures_channel::mpsc::unbounded();
    let clock = super::super::wall::Clock::new(&plan).unwrap().unwrap();
    let mut host = crate::Host::start_measured(
        plan,
        (1, "/", |engine| {
            clock.boot(engine);
            engine.set_activities(true, None);
        }),
        calls,
        (),
        (540, 480),
        exact_linux_api::desktop_links(),
        Box::new(crate::font::Measurer),
    )
    .unwrap();
    host.activities = Some(Box::new(Service::new(placement, output)));
    host.settle().unwrap();
    host.frame().unwrap();
    (host, inbox)
}

fn press(host: &mut crate::Host<impl crate::Calls>, button: &str) {
    let id = host
        .find(button)
        .unwrap_or_else(|| panic!("missing {button}"));
    host.press(id).unwrap();
    host.frame().unwrap();
}

fn shown(inbox: &mut Inbox, status: &str) -> (String, u64) {
    let Output::Show(id, rev, rows) = inbox.try_recv().unwrap() else {
        panic!("no window")
    };
    assert!(rows.iter().any(|r| r.text.contains(status)));
    (id, rev)
}

fn deliver(host: &mut crate::Host<impl crate::Calls>, event: Event) {
    use super::super::{backend::Backend, worker::Action};
    host.input(Action::Activity(event)).unwrap();
    host.frame().unwrap();
}

#[test]
fn seeded_activity_waits_for_its_draw_and_retires_on_close() {
    let (mut host, mut inbox) = session();
    press(&mut host, "follow");
    let (id, first) = shown(&mut inbox, "On time");
    assert_eq!(host.unanswered(), 1);
    assert!(host.find("active").is_none());
    deliver(&mut host, Event::Drawn(id.clone(), first + 1));
    assert_eq!(host.unanswered(), 1);
    deliver(&mut host, Event::Drawn(id.clone(), first));
    assert_eq!(host.text("receipt").as_deref(), Some("Tracking confirmed"));
    press(&mut host, "later");
    let (same, updated) = shown(&mut inbox, "Delayed by 10 minutes");
    assert_eq!(id, same);
    deliver(&mut host, Event::Drawn(id.clone(), first));
    assert_eq!(host.unanswered(), 1);
    deliver(&mut host, Event::Drawn(id.clone(), updated));
    assert_eq!(host.unanswered(), 0);
    press(&mut host, "end");
    assert!(matches!(inbox.try_recv(),Ok(Output::Close(k)) if k==id));
    deliver(&mut host, Event::Closed(id.clone()));
    assert_eq!(host.unanswered(), 0);
    assert!(host.find("follow").is_some());
    press(&mut host, "follow");
    let (next, seq) = shown(&mut inbox, "On time");
    assert_ne!(id, next);
    deliver(&mut host, Event::Closed(next.clone()));
    deliver(&mut host, Event::Drawn(next, seq));
    assert_eq!(host.unanswered(), 0);
    assert!(host.find("active").is_none());
}

#[test]
fn seeded_activity_retires_a_hidden_start_and_restores_a_hidden_update() {
    let (mut host, mut inbox) = session();
    press(&mut host, "follow");
    let (old, seq) = shown(&mut inbox, "On time");
    let due = service(&mut host).deadline().unwrap();
    service(&mut host).advance(due + 1.).unwrap();
    host.settle().unwrap();
    assert_eq!(host.unanswered(), 0);
    assert!(matches!(inbox.try_recv(),Ok(Output::Close(k)) if k==old));
    deliver(&mut host, Event::Drawn(old, seq));
    assert!(service(&mut host).active.is_empty());
    press(&mut host, "follow");
    let (id, seq) = shown(&mut inbox, "On time");
    deliver(&mut host, Event::Drawn(id.clone(), seq));
    let before = service(&mut host).active[&id].state.clone();
    press(&mut host, "later");
    let (_, update) = shown(&mut inbox, "Delayed by 10 minutes");
    let due = service(&mut host).pending[&id].limit;
    service(&mut host).advance(due + 1.).unwrap();
    assert_eq!(shown(&mut inbox, "On time").0, id);
    deliver(&mut host, Event::Drawn(id.clone(), update));
    assert_eq!(service(&mut host).active[&id].state, before);
    assert_eq!(host.unanswered(), 0);
    press(&mut host, "later");
    let (_, retry) = shown(&mut inbox, "Delayed by 10 minutes");
    deliver(&mut host, Event::Drawn(id.clone(), retry));
    assert_ne!(service(&mut host).active[&id].state, before);
    deliver(&mut host, Event::Closed(id));
    assert!(service(&mut host).active.is_empty());
    assert!(host.find("follow").is_some());
}

#[test]
fn seeded_activity_refuses_foreign_or_retired_ids_and_oversized_states() {
    let (mut first, mut inbox) = session();
    let (mut other, _) = session();
    press(&mut first, "follow");
    let (id, rev) = shown(&mut inbox, "On time");
    deliver(&mut first, Event::Drawn(id.clone(), rev));
    let active = &service(&mut first).active[&id];
    let state = active
        .render
        .host
        .engine
        .slot_by_name(contract::snapshot::STATE_SLOT)
        .unwrap()
        .clone();
    let descriptor = Value::str(&service(&mut first).entry.signatures["updateActivity"]);
    let args = [Value::str(&id), state, descriptor];
    assert!(service(&mut other)
        .request("updateActivity", &args)
        .is_err());
    let mut bad = args.clone();
    bad[1] = Value::record(vec![
        Value::str(&"x".repeat(4096)),
        Value::str("San Jose"),
        Value::Number(55.),
        Value::Number(0.),
        Value::str("Boarding"),
    ]);
    assert!(service(&mut first).request("updateActivity", &bad).is_err());
    bad[1] = Value::Unit;
    assert!(service(&mut first).request("updateActivity", &bad).is_err());
    assert_eq!(service(&mut first).active.len(), 1);
    press(&mut first, "end");
    deliver(&mut first, Event::Closed(id));
    assert!(service(&mut first)
        .request("updateActivity", &args)
        .is_err());
}

#[test]
fn seeded_activity_reserves_capacity_before_first_paint() {
    let (mut host, _inbox) = session();
    let start = "startActivity";
    let args = [
        Value::str("departure"),
        Value::record(vec![
            Value::str("Palo Alto"),
            Value::str("San Jose"),
            Value::Number(55.),
            Value::Number(300_000.),
            Value::str("Boarding"),
        ]),
        Value::str(&service(&mut host).entry.signatures[start]),
    ];
    let mailbox = std::sync::Arc::new(crate::answer::Mailbox::default());
    for key in 1..=64 {
        service(&mut host).call(start, &args, Answer::to(key, mailbox.clone()));
    }
    assert_eq!(service(&mut host).pending.len(), 64);
    assert!(service(&mut host).request(start, &args).is_err());
    let dismiss = service(&mut host).pending.keys().next().unwrap().clone();
    deliver(&mut host, Event::Closed(dismiss));
    assert!(service(&mut host).request(start, &args).is_ok());
}

#[test]
fn seeded_activity_static_text_needs_no_periodic_wake() {
    let root = tempfile::tempdir().unwrap();
    for file in ["app.contract", "app.json"] {
        std::fs::copy(fixture().join(file), root.path().join(file)).unwrap();
    }
    let source = std::fs::read_to_string(fixture().join("activities.contract")).unwrap();
    let text = source.replace(
        r#"time datetime=at format="countdown""#,
        r#"text "Followed""#,
    );
    std::fs::write(root.path().join("activities.contract"), text).unwrap();
    let (mut host, mut inbox) = open(load(root.path()).unwrap());
    press(&mut host, "follow");
    let (id, rev) = shown(&mut inbox, "Followed");
    deliver(&mut host, Event::Drawn(id.clone(), rev));
    assert!(service(&mut host).deadline().is_none());
    press(&mut host, "later");
    shown(&mut inbox, "Delayed by 10 minutes");
    let due = service(&mut host).deadline().unwrap();
    service(&mut host).advance(due + 1.).unwrap();
    assert_eq!(shown(&mut inbox, "On time").0, id);
    assert!(service(&mut host).deadline().is_none());
}

#[test]
fn seeded_activity_loader_rechecks_the_plans_and_policy_after_a_valid_checksum() {
    use sha2::{Digest, Sha256};

    let Local { plan, .. } = load(fixture()).unwrap();
    let app = api::activity::compile(fixture(), &plan, false).unwrap();
    assert_eq!(app.provider(&plan), api::Provider::Activities);
    let bytes = api::encode(&app, &plan).unwrap();
    assert!(api::decode(&bytes).is_err());
    let loaded = api::activity::decode(&bytes).unwrap();
    assert_eq!(loaded.placement.kind, "departure");
    assert_eq!(loaded.placement.plan.app_id, plan.app_id);

    let mut parts = bytes[32..].splitn(3, |b| *b == b'\n');
    let header = parts.next().unwrap();
    let section = parts.next().unwrap();
    let programs = parts.next().unwrap();
    let replace = |input: &[u8], from: &str, to: &str| {
        let text = std::str::from_utf8(input).unwrap();
        assert!(text.contains(from));
        text.replace(from, to).into_bytes()
    };
    let refuse = |header: &[u8], section: &[u8], plans: &[u8]| {
        let body = [header, b"\n", section, b"\n", plans].concat();
        let mut stamped = Sha256::digest(&body).to_vec();
        stamped.extend(body);
        let reason = api::activity::decode(&stamped)
            .err()
            .expect("invalid package accepted");
        assert!(
            reason.contains("Rebuild the Linux activity package"),
            "{reason}"
        );
    };
    refuse(
        &replace(header, "local-activities-v1", "plain-v2"),
        section,
        programs,
    );
    refuse(
        &replace(header, &plan.app_id, "org.other.board"),
        section,
        programs,
    );
    refuse(
        header,
        &replace(section, "\"push\":false", "\"push\":true"),
        programs,
    );
    refuse(
        header,
        &replace(section, "\"departure\"", "\"another\""),
        programs,
    );
    refuse(header, section, &programs[1..]);
    let mut other = app.clone();
    let Some(api::Payload::Activities(entry)) = &mut other.payload else {
        panic!()
    };
    entry.plan.app_id = "org.other.board".into();
    let wrong = api::encode(&other, &plan).unwrap();
    assert!(api::activity::decode(&wrong).is_err());
    let mut unbound = programs.to_vec();
    let start = b"startActivity";
    let index = unbound
        .windows(start.len())
        .position(|s| s == start)
        .unwrap();
    unbound[index..index + start.len()].copy_from_slice(b"otherActivity");
    refuse(header, section, &unbound);
}

#[test]
fn seeded_activity_enforces_the_compiler_payload_limit_at_runtime() {
    let entry = load(fixture()).unwrap().placement;
    let digest = contract::snapshot::shape_digest(&entry.plan);
    let state = serde_json::json!({
        "station":"A/B","destination":"San Jose","train":55.0,"at":300000.0,"status":""
    });
    let bytes =
        contract::snapshot::payload_bytes(&entry.kind, &"0".repeat(64), &digest, &state).unwrap();
    let value = |length: usize| {
        Value::record(vec![
            Value::str("A/B"),
            Value::str("San Jose"),
            Value::Number(55.),
            Value::Number(300000.),
            Value::str(&"x".repeat(length)),
        ])
    };
    entry.encode(&value(4096 - bytes)).unwrap();
    assert!(entry.encode(&value(4097 - bytes)).is_err());
}

fn combined(root: &Path) -> (api::App, exact_plan::Plan) {
    for file in ["activities.contract", "app.json"] {
        std::fs::copy(fixture().join(file), root.join(file)).unwrap();
    }
    let source = std::fs::read_to_string(fixture().join("app.contract")).unwrap()
        .replace("component App:", "component App:\n  state n = 1\n  resource train = board(n) as shape number\n  action changeStation:\n    n = n + 1")
        .replace("train=101", "train=train")
        .replace("      text \"Mountain View\"", "      button \"Next\" press=changeStation testId=\"next\"\n      text \"Mountain View\"");
    std::fs::write(root.join("app.contract"), source).unwrap();
    let plan = compile_plan(root).unwrap();
    assert!(api::activity::compile(root, &plan, false).is_err());
    assert!(api::live::describe(root, &plan, false, "schedule").is_err());
    let app = api::activity::compile_for(root, &plan, false, Some("schedule")).unwrap();
    assert_eq!(app.provider(&plan), api::Provider::ActivityQueries);
    (app, plan)
}

#[test]
fn seeded_activity_queries_bind_the_worker_and_the_whole_placement() {
    use sha2::{Digest, Sha256};
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(api::live::FILE);
    let (mut app, plan) = combined(folder.path());
    assert!(api::encode(&app, &plan).is_err());
    std::fs::write(&file, b"schedule").unwrap();
    api::live::seal(&mut app, &plan, &file).unwrap();
    let bytes = api::encode(&app, &plan).unwrap();
    api::activity::decode_queries(&bytes, &file).unwrap();
    assert!(api::activity::decode(&bytes).is_err());
    assert!(api::live::decode(&bytes, &file, api::Provider::TimedQueries).is_err());
    let body = &bytes[32..];
    for word in ["Train departure", "board", "schedule"] {
        let mut changed = body.to_vec();
        let at = body
            .windows(word.len())
            .rposition(|v| v == word.as_bytes())
            .unwrap();
        changed[at] ^= 0x20;
        let mut stamped = Sha256::digest(&changed).to_vec();
        stamped.extend(changed);
        let err = api::activity::decode_queries(&stamped, &file)
            .err()
            .unwrap();
        assert!(
            err.contains("worker and plan do not match"),
            "{word}: {err}"
        );
    }
    std::fs::write(&file, b"replacement").unwrap();
    assert!(api::activity::decode_queries(&bytes, &file).is_err());
    let plain = load(fixture()).unwrap();
    let mut mixed = app;
    api::live::seal(&mut mixed, &plain.plan, &file).unwrap();
    let bytes = api::encode(&mixed, &plain.plan).unwrap();
    assert!(api::activity::decode_queries(&bytes, &file).is_err());
}

#[test]
fn seeded_activity_queries_finish_independently_of_a_pending_draw() {
    struct Schedule(std::sync::mpsc::Sender<Answer>);
    impl crate::Calls for Schedule {
        fn call(&mut self, name: &str, _: &[Value], answer: Answer) {
            assert_eq!(name, "board");
            self.0.send(answer).unwrap();
        }
    }
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(api::live::FILE);
    let (mut app, plan) = combined(folder.path());
    std::fs::write(&file, b"schedule").unwrap();
    api::live::seal(&mut app, &plan, &file).unwrap();
    let local = api::activity::decode_queries(&api::encode(&app, &plan).unwrap(), &file).unwrap();
    let (send, calls) = std::sync::mpsc::channel();
    let (mut host, mut inbox) = open_with(local, Schedule(send));
    calls.try_recv().unwrap().give(Ok(Value::Number(131.)));
    host.settle().unwrap();
    host.frame().unwrap();
    press(&mut host, "follow");
    let (id, rev) = shown(&mut inbox, "Train 131");
    press(&mut host, "next");
    assert_eq!(host.unanswered(), 2);
    calls
        .try_recv()
        .unwrap()
        .give(Err("schedule unavailable".into()));
    host.settle().unwrap();
    assert_eq!(host.unanswered(), 1);
    deliver(&mut host, Event::Drawn(id.clone(), rev));
    assert_eq!(host.unanswered(), 0);
    assert!(host.find("active").is_some());
    press(&mut host, "next");
    let pending = calls.try_recv().unwrap();
    deliver(&mut host, Event::Closed(id.clone()));
    assert!(matches!(inbox.try_recv(), Ok(Output::Close(closed)) if id == closed));
    assert_eq!(host.unanswered(), 1);
    pending.give(Ok(Value::Number(129.)));
    host.settle().unwrap();
    host.frame().unwrap();
    press(&mut host, "follow");
    shown(&mut inbox, "Train 129");
    assert!(matches!(
        calls.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
}
