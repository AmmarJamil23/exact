use super::*;
use exact_runner::{Answer, DataError, Dispatch, Outcome, Request, Store, Value};

/// The host work these tests hand out (LLP 1047.001 D12).
struct TestWork;
impl exact_runner::HostWork for TestWork {}

#[derive(Default)]
pub(in crate::presenter) struct Held {
    ready: bool,
    held: bool,
    settled: usize,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl DataSource for Held {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }

    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Later(Request::continuation::<TestWork>(1)))
    }

    fn dispatch(&mut self, token: u64, _: &Store) -> Dispatch {
        assert_eq!(token, 1);
        self.held = true;
        Dispatch::Held
    }

    fn release(&mut self, _: &Store) -> Vec<(u64, Dispatch)> {
        if self.ready && self.held {
            self.held = false;
            vec![(1, Dispatch::Again)]
        } else {
            Vec::new()
        }
    }

    fn abort_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        assert!(matches!(outcome, Outcome::Response(r) if r.status == 200));
        self.settled += 1;
        Ok(Answer::Now(Value::Bool(true)))
    }
}

#[test]
fn a_wake_without_a_reply_releases_held_work() {
    let plan = crate::test_plan(
        r#"component App
  mutation result as shape bool
  action start
    send result = work()
  view
    column width=200 height=200
      button press=start testId="start"
        text "Start"
      match result
        case some(value)
          text "Completed" testId="completed"
        case none
          text "Waiting"
"#,
    );
    let (mut p, error) = Presenter::boot_with(
        &plan,
        Held::default(),
        (200., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let k = p.host.kernel();
    let start = k.node_by_key(k.find_by_test_id("start")[0]).unwrap().id;
    p.tap(start).unwrap();
    assert!(p.host.runner().has_pending());
    assert!(p.parked.contains_key(&1));

    assert_eq!(p.pump(0.), None);
    assert!(p.parked.contains_key(&1), "still waiting on the source");

    // A secret lease becomes ready and wakes the host without a reply or topic.
    let source = p.host.runner_mut().data();
    source.ready = true;
    source.wake.as_ref().unwrap()();
    assert!(!p.host.has_announced());
    assert!(p.executor.drain().is_empty());
    assert_eq!(p.pump(0.), None);
    assert!(p.parked.is_empty(), "the wake releases the parked request");

    assert_eq!(p.pump(0.), None);
    assert!(!p.host.runner().has_pending());
    assert_eq!(p.host.kernel().find_by_test_id("completed").len(), 1);
    assert_eq!(p.pump(0.), None);
    assert_eq!(p.host.runner_mut().data().settled, 1);
}

/// Holds every call it is asked for until `release` names one.
#[derive(Default)]
struct Holding {
    asked: u64,
    release: Option<u64>,
}

impl DataSource for Holding {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        self.asked += 1;
        Ok(Answer::Later(Request::continuation::<TestWork>(self.asked)))
    }
    fn dispatch(&mut self, _: u64, _: &Store) -> Dispatch {
        Dispatch::Held
    }
    fn release(&mut self, _: &Store) -> Vec<(u64, Dispatch)> {
        let token = self.release.take();
        token
            .map(|t| vec![(t, Dispatch::Again)])
            .unwrap_or_default()
    }
    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        Ok(Answer::Now(Value::Number(1.0)))
    }
}

/// A held request newer arguments replaced goes with them; the one still in
/// flight stays parked, and runs when its source releases it.
#[test]
fn a_held_request_the_runner_let_go_is_not_kept() {
    let plan = crate::test_plan(
        r#"component App
  state n = 0
  state m = 0
  resource item = item(n) as shape number
  action bump
    n = n + 1
  action nudge
    m = m + 1
  view
    column width=200 height=200
      button press=bump testId="bump"
        text `${n}`
      button press=nudge testId="nudge"
        text `${m}`
"#,
    );
    let (mut p, error) = Presenter::boot_with(
        &plan,
        Holding::default(),
        (200., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let press = |p: &mut Presenter<Holding>, id: &str| {
        let k = p.host.kernel();
        let view = k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id;
        p.tap(view).unwrap();
    };
    assert_eq!(p.parked.len(), 1);
    for _ in 0..3 {
        press(&mut p, "bump");
    }
    assert_eq!(p.host.runner_mut().data().asked, 4);
    let parked: Vec<u64> = p.parked.keys().copied().collect();
    assert_eq!(parked, [4], "only the request in flight is parked");
    // A commit that changes nothing it reads keeps it, until released.
    press(&mut p, "nudge");
    assert!(p.parked.contains_key(&4));
    p.host.runner_mut().data().release = Some(4);
    press(&mut p, "nudge");
    assert!(p.parked.is_empty(), "a request released runs");
}

#[cfg(unix)]
struct Oversized;

#[cfg(unix)]
impl DataSource for Oversized {
    fn grants(&self) -> &str {
        "net.fetch https://held.test"
    }
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        let mut request = Request::get("https://held.test/refused");
        request.body = Vec::with_capacity((4 << 20) + 1);
        Ok(Answer::Later(request))
    }
    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        assert!(matches!(outcome, Outcome::Failed {
            kind: exact_runner::FailureKind::Refused, ref message,
        } if message.contains("request bytes (maximum 4194304, including URL, headers and body)")));
        Ok(Answer::Now(Value::Bool(true)))
    }
}

#[test]
#[cfg(unix)]
#[allow(unsafe_code)]
fn an_empty_pump_delivers_a_refusal_from_waiting_admission() {
    use exact_runner::{RequestClass, RequestOut, Work};
    use std::sync::mpsc::channel;
    use std::time::Duration;
    let plan = crate::test_plan(
        r#"component App
  mutation result as shape bool
  action start
    send result = work()
  view
    button press=start testId="start"
      text "Start"
"#,
    );
    let (mut p, error) = Presenter::boot_with(
        &plan,
        crate::test_source(Oversized),
        (200., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let request = |ticket, request, class| RequestOut {
        completion: None,
        ticket,
        request,
        class,
        target: "fixture".into(),
        forced: false,
    };
    let (sent, replies) = channel();
    for ticket in 1000..1016 {
        let sent = sent.clone();
        p.executor
            .run(
                request(
                    ticket,
                    Request::continuation::<TestWork>(ticket),
                    RequestClass::Ordered,
                ),
                Some(Work::Later(Box::new(move |reply| {
                    sent.send(reply).unwrap();
                }))),
            )
            .unwrap();
    }
    p.executor
        .run(
            request(
                1016,
                Request::post_json("https://held.test/cancelled", "{}"),
                RequestClass::Read,
            ),
            None,
        )
        .unwrap();
    let k = p.host.kernel();
    let start = k.node_by_key(k.find_by_test_id("start")[0]).unwrap().id;
    p.tap(start).unwrap();
    assert!(p.host.runner().has_pending());
    assert!(!p.host.has_ordered_request_refusals());
    p.executor.cancel(&[1016]);
    // A handoff reserves its outcome's ceiling as it starts, so the lane runs
    // only as many as its bytes hold. The rest fill the sixteen while queued
    // and start as those answer.
    for _ in 0..16 {
        let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
        reply.send(Outcome::Storage(Vec::new()));
    }
    while p.host.runner().has_pending() {
        let mut poll = libc::pollfd {
            fd: p.executor.fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        assert!(
            unsafe { libc::poll(&mut poll, 1, 10_000) } > 0,
            "the refusal must wake its pump"
        );
        assert_eq!(p.pump(0.), None);
    }
    assert!(p.executor.ordered_idle());
    assert!(!p.host.has_ordered_request_refusals());
}
