use exact_windows::{Display, Frame, Held, Input::*};

fn boot() -> Display {
    let plan = contract::compile(include_str!("tally.contract")).unwrap();
    Display::boot(
        exact_plan::Plan::decode(&plan.encode()).unwrap(),
        (320, 240),
        96,
    )
    .unwrap()
}

#[test]
fn pointer_and_keyboard_reach_the_visible_controls() {
    let mut display = boot();
    let mut frames = Vec::new();
    let mut show = |frame: Frame, _| {
        frames.push(frame.clone());
        Ok(frame)
    };
    display.dispatch(Expose, &mut show).unwrap();
    let button = display.host.presented().unwrap().controls[0].rect;
    let (x, y) = (button.x + 8, button.y + 8);
    let targets = display.targets();
    let pressed = targets.capture(Down(x, y));
    let released = targets.capture(Up(x, y));
    display.deliver(pressed, &mut show).unwrap();
    display.deliver(released, &mut show).unwrap();
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 1"));
    let added = display.host.presented().unwrap().frame.clone();
    display
        .dispatch(Stroke("Enter", Held::default(), true), &mut show)
        .unwrap();
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 1"));
    display
        .dispatch(Stroke("Tab", Held::default(), false), &mut show)
        .unwrap();
    display
        .dispatch(Stroke("Enter", Held::default(), false), &mut show)
        .unwrap();
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 0"));
    display.dispatch(Resize((640, 300), 96), &mut show).unwrap();
    assert_eq!(frames.last().unwrap().width, 640);
    assert_ne!(frames[0], added);
}

const TITLE: &str = "head title=`来場者 ${count}`";

fn tally_with(head: &str) -> String {
    format!(
        "{}\n      {head}\n",
        include_str!("tally.contract").trim_end()
    )
}

#[test]
fn seeded_caption_cannot_depend_on_mount_order() {
    let with = |head| contract::compile(&tally_with(head)).unwrap();
    let mut display = Display::boot(with(TITLE), (320, 240), 96).unwrap();
    display.dispatch(Expose, |f, _| Ok(f)).unwrap();
    assert_eq!(display.host.title(), Some("来場者 0"));
    for invalid in [
        "head title=\"A\"\n      head title=\"B\"",
        "if count == 1\n        head title=\"A\"",
        "head title=\"A\" description=\"B\"",
    ] {
        assert!(
            Display::boot(with(invalid), (320, 240), 96).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn seeded_keyboard_record_keeps_the_key_modifiers_and_repeat() {
    let source = r#"component App:
  state result = ""
  action readKey(key: string, e: KeyboardEvent):
    result = `${key} ${e.key} ${e.shiftKey} ${e.ctrlKey} ${e.altKey} ${e.metaKey} ${e.repeat}`
    preventDefault()
  view:
    column keydown=readKey:
      text result testId="result"
"#;
    let mut app = Display::boot(contract::compile(source).unwrap(), (640, 480), 96).unwrap();
    app.dispatch(Expose, |f, _| Ok(f)).unwrap();
    for ([shift, control, alt, meta, repeat], flags) in [
        (
            [true, false, false, false, true],
            "true false false false true",
        ),
        (
            [false, true, true, false, false],
            "false true true false false",
        ),
        (
            [false, false, true, true, true],
            "false false true true true",
        ),
        ([false; 5], "false false false false false"),
    ] {
        let held = Held {
            shift,
            control,
            alt,
            meta,
        };
        app.dispatch(Stroke("ArrowDown", held, repeat), |f, _| Ok(f))
            .unwrap();
        assert_eq!(
            app.host.text("result"),
            Some(format!("ArrowDown ArrowDown {flags}"))
        );
    }
}

#[test]
fn seeded_context_request_uses_the_presented_control_without_pressing() {
    let source = r#"component App:
  state result = 0
  action choose(n: number):
    result = n
  view:
    column:
      button "Open" height=48 press=choose(9) contextmenu=choose(1)
      button "Copy" height=48 press=choose(8) contextmenu=choose(2)
      button "Unavailable" height=48 disabled=true contextmenu=choose(3)
      text `Selected: ${result}` testId="result"
"#;
    let mut app = Display::boot(contract::compile(source).unwrap(), (640, 480), 192).unwrap();
    let show = |f, _| Ok(f);
    app.dispatch(Expose, show).unwrap();
    let at = |n: usize| {
        let r = app.host.presented().unwrap().controls[n].rect;
        Context(Some((2 * r.x + 12, 2 * r.y + 20)))
    };
    let (second, disabled) = (at(1), at(2));
    app.dispatch(Stroke("Tab", Held::default(), false), show)
        .unwrap();
    app.dispatch(second, show).unwrap();
    assert_eq!(app.host.text("result").as_deref(), Some("Selected: 2"));
    app.dispatch(disabled, show).unwrap();
    assert_eq!(app.host.text("result").as_deref(), Some("Selected: 2"));
    app.dispatch(Context(None), show).unwrap();
    assert_eq!(app.host.text("result").as_deref(), Some("Selected: 1"));
    let stale = app.targets().capture(second);
    app.dispatch(Resize((680, 480), 192), show).unwrap();
    app.deliver(stale, show).unwrap();
    assert_eq!(app.host.text("result").as_deref(), Some("Selected: 1"));
    app.dispatch(second, show).unwrap();
    assert_eq!(app.host.text("result").as_deref(), Some("Selected: 2"));
}

#[test]
#[cfg(feature = "shortcut-menu")]
fn seeded_shortcut_uses_the_current_selection_exactly_once() {
    let source = r#"component App:
  state selected = "None"
  state result = ""
  action select:
    selected = "Tea"
  action save:
    result = `${result}${selected}`
  action refresh:
    selected = "Water"
  view:
    column:
      button "Open" height=40 press=refresh contextmenu=select contextPopover="actions"
      text `Result: ${result}` testId="result"
      column id="actions" role="menu" popover="auto":
        button `Save ${selected}` press=save popovertarget="actions" popovertargetaction="hide"
        button "Disabled" press=save disabled=true popovertarget="actions" popovertargetaction="hide"
"#;
    let mut app = Display::boot(contract::compile(source).unwrap(), (640, 480), 96).unwrap();
    let show = |f, _| Ok(f);
    app.dispatch(Expose, show).unwrap();
    let request = Context(Some((12, 12)));
    app.dispatch(request, show).unwrap();
    let first = app.host.shortcut().unwrap();
    assert_eq!(
        first.actions,
        [("Save Tea".into(), true), ("Disabled".into(), false)]
    );
    app.host.invoke_shortcut(&first, 1).unwrap();
    app.dispatch(request, show).unwrap();
    let replaced = app.host.shortcut().unwrap();
    for event in [Down(12, 12), Up(12, 12)] {
        app.dispatch(event, show).unwrap();
    }
    app.host.invoke_shortcut(&replaced, 0).unwrap();
    assert_eq!(app.host.text("result").as_deref(), Some("Result: "));
    app.dispatch(request, show).unwrap();
    let live = app.host.shortcut().unwrap();
    app.host.invoke_shortcut(&live, 0).unwrap();
    app.host.invoke_shortcut(&live, 0).unwrap();
    assert_eq!(app.host.text("result").as_deref(), Some("Result: Tea"));

    for unsupported in [
        source.replace("role=\"menu\"", "role=\"group\""),
        source.replace("action select:", "action select:\n    preventDefault()"),
        source.replace("Disabled", &"x".repeat(257)),
        source.replace(
            "popovertargetaction=\"hide\"",
            "popovertargetaction=\"show\"",
        ),
    ] {
        let mut other =
            Display::boot(contract::compile(&unsupported).unwrap(), (640, 480), 96).unwrap();
        other.dispatch(Expose, show).unwrap();
        other.dispatch(request, show).unwrap();
        assert!(other.host.shortcut().is_none(), "opened {unsupported}");
    }
}

#[test]
fn seeded_lost_capture_and_failed_present() {
    let mut display = boot();
    display.dispatch(Expose, |f, _| Ok(f)).unwrap();
    let button = display.host.presented().unwrap().controls[0].rect;
    let (x, y) = (button.x + 8, button.y + 8);
    for input in [Down(x, y), Cancel, Up(x, y)] {
        display.dispatch(input, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 0"));
    display
        .dispatch(Resize((320, 240), 96), |_, _| panic!("idle repaint"))
        .unwrap();
    let refused = display.dispatch(Resize((640, 300), 96), |_, _| Err("lost surface".into()));
    assert_eq!(refused.unwrap_err(), "lost surface");
    assert_eq!(display.host.presented().unwrap().frame.width, 320);
    assert!(display.host.stale());
}

#[test]
fn seeded_queued_click_never_activates_the_replacement_at_the_same_pixel() {
    let plan = contract::compile(
        r#"component App
  state picked = 0
  action setRow(n: number)
    picked = n
  view
    column
      text `Selected: ${picked}` testId="picked"
      scroll height=80
        for n in [1, 2, 3, 4, 5, 6] key=n
          button `Item ${n}` height=40 press=setRow(n)
"#,
    )
    .unwrap();
    let mut display = Display::boot(plan, (640, 480), 192).unwrap();
    display.dispatch(Expose, |f, _| Ok(f)).unwrap();
    let first = display.host.presented().unwrap().controls[0].rect;
    let (x, y) = (2 * (first.x + 10), 2 * (first.y + 10));
    let targets = display.targets();
    let queued = [targets.capture(Down(x, y)), targets.capture(Up(x, y))];
    display.dispatch(Wheel(x, y, 40.0), |f, _| Ok(f)).unwrap();
    for event in queued {
        display.deliver(event, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(display.host.text("picked").as_deref(), Some("Selected: 0"));
    for event in [Down(x, y), Up(x, y)] {
        display.dispatch(event, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(display.host.text("picked").as_deref(), Some("Selected: 2"));
    let expected = display.host.presented().unwrap().frame.clone();
    let mut replay = None;
    display
        .dispatch(Expose, |frame, _| {
            replay = Some(frame.clone());
            Ok(frame)
        })
        .unwrap();
    assert_eq!(replay.as_ref(), Some(&expected));
    assert!(!display
        .dispatch(Close, |_, _| panic!("paint on exit"))
        .unwrap());
}

#[test]
fn seeded_inactive_editor_is_refused_at_boot() {
    let plan = contract::compile(
        r#"routes nav:
  home "/":
    edit "/edit"
component App:
  state name = ""
  action rename(v: string):
    name = v
  action open:
    nav = push(nav, "/edit")
  view:
    column:
      button "Edit" press=open
      if top(nav).name == "edit":
        input value=name input=rename aria-label="Name"
"#,
    )
    .unwrap();
    refused(plan, "text services");
}

fn refused(plan: exact_plan::Plan, reason: &str) {
    match Display::boot(plan, (320, 240), 96) {
        Err(error) => assert!(error.contains(reason), "expected {reason} in {error}"),
        Ok(_) => panic!("admitted a plan without {reason}"),
    }
}

#[test]
fn seeded_directory_answer_wakes_only_its_linked_display() {
    use exact_plan::Value;
    use exact_windows::{Answer, Calls, Sources};
    use std::sync::mpsc::{channel, Sender};

    struct Folder(Sender<Answer>);
    impl Calls for Folder {
        fn call(&mut self, name: &str, args: &[Value], answer: Answer) {
            assert_eq!(name, "folder");
            assert!(args.is_empty());
            self.0.send(answer).unwrap();
        }
    }
    impl Sources for Folder {
        const NAMES: &'static [&'static str] = &["folder"];
    }
    let source = r#"type Folder = { name: string }
component App:
  resource root = folder() as shape Folder else empty()
  view:
    text (pending(root) ? "Opening" : root.name) testId="name"
"#;
    let plan = contract::compile(source).unwrap();
    refused(plan.clone(), "folder");
    let (tx, answers) = channel();
    let (waker, wakes) = channel();
    let mut display = Display::with_calls(
        plan.clone(),
        Folder(tx.clone()),
        (320, 240),
        96,
        move || {
            waker.send(()).unwrap();
        },
    )
    .unwrap();
    let show = |f, _| Ok(f);
    display.dispatch(Expose, show).unwrap();
    assert_eq!(display.host.text("name").unwrap(), "Opening");
    let answer = answers.try_recv().unwrap();
    std::thread::spawn(move || answer.give(Ok(Value::record(vec![Value::str("Sketches")]))))
        .join()
        .unwrap();
    wakes.try_recv().expect("worker stayed asleep");
    let mut painted = false;
    display
        .dispatch(Tick, |f, _| {
            painted = true;
            Ok(f)
        })
        .unwrap();
    assert!(painted);
    assert_eq!(display.host.text("name").unwrap(), "Sketches");
    display
        .dispatch(Tick, |_, _| panic!("idle repaint"))
        .unwrap();
    let closed = Display::with_calls(plan, Folder(tx.clone()), (320, 240), 96, || {
        panic!("an answer woke a closed window")
    })
    .unwrap();
    let late = answers.try_recv().unwrap();
    drop(closed);
    late.give(Ok(Value::record(vec![Value::str("Retired")])));
    assert_eq!(display.host.text("name").unwrap(), "Sketches");
    let wrong = contract::compile(&source.replace("folder()", "other()")).unwrap();
    assert!(Display::with_calls(wrong, Folder(tx), (320, 240), 96, || {}).is_err());
    assert!(answers.try_recv().is_err());
}

#[test]
fn seeded_unlinked_sources_and_images_are_refused_at_boot() {
    let source = r#"type Word = { word: string }
component App:
  resource label = lookup() as shape Word else empty()
  view:
    text label.word
"#;
    refused(contract::compile(source).unwrap(), "lookup");
    refused(
        contract::compile(include_str!(
            "../../../apps/web-fixture/requests/scalar.contract"
        ))
        .unwrap(),
        "HTTP",
    );
    refused(
        contract::compile(
            "component App:\n  view:\n    image \"cover.png\" aria-label=\"Cover\"\n",
        )
        .unwrap(),
        "Image",
    );
}

#[test]
fn seeded_monitor_change_preserves_the_tally_and_targets_the_displayed_button() {
    let mut display = boot();
    display.dispatch(Expose, |f, _| Ok(f)).unwrap();
    let original = display.host.presented().unwrap().frame.clone();
    let button = display.host.presented().unwrap().controls[0].rect;
    for (dpi, pixels) in [(120, (400, 300)), (144, (480, 360)), (192, (640, 480))] {
        let mut shown = Vec::new();
        display
            .dispatch(Resize(pixels, dpi), |frame, dest| {
                assert!(frame == original, "layout changed at {dpi} DPI");
                shown.push(dest);
                Ok(frame)
            })
            .unwrap();
        assert_eq!(shown, [pixels]);
        display
            .dispatch(Resize(pixels, dpi), |_, _| panic!("unchanged client"))
            .unwrap();
    }
    // The unscaled coordinates are above the button at double density.
    let (x, y) = (button.x + 8, button.y + 8);
    for input in [Down(x, y), Up(x, y), Down(x * 2, y * 2), Up(-1, y * 2)] {
        display.dispatch(input, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 0"));
    for input in [Down(x * 2, y * 2), Up(x * 2, y * 2)] {
        display.dispatch(input, |f, _| Ok(f)).unwrap();
    }
    display
        .dispatch(Resize((0, 0), 96), |_, _| panic!("empty client"))
        .unwrap();
    display
        .dispatch(Resize((640, 480), 96), |f, _| Ok(f))
        .unwrap();
    assert_eq!(display.host.size(), (640, 480));
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 1"));
}

#[test]
fn fractional_scale_covers_the_last_pixel_and_refuses_an_unknown_dpi() {
    let plan = contract::compile(include_str!("tally.contract")).unwrap();
    let mut display = Display::boot(plan, (401, 299), 120).unwrap();
    assert_eq!(display.host.size(), (321, 239));
    display
        .dispatch(Expose, |f, dest| {
            assert_eq!(dest, (401, 299));
            Ok(f)
        })
        .unwrap();
    assert!(display
        .dispatch(Resize((400, 300), 0), |_, _| panic!("invalid DPI"))
        .is_err());
    assert_eq!(display.host.size(), (321, 239));
}

#[test]
fn seeded_failed_scale_only_present_can_be_retried() {
    let mut display = boot();
    display.dispatch(Expose, |frame, _| Ok(frame)).unwrap();
    let scaled = || Resize((480, 360), 144);
    let lost = display.dispatch(scaled(), |_, _| Err("lost frame".into()));
    assert_eq!(lost.unwrap_err(), "lost frame");
    let mut retried = false;
    display
        .dispatch(scaled(), |frame, dest| {
            assert_eq!(dest, (480, 360));
            retried = true;
            Ok(frame)
        })
        .unwrap();
    assert!(retried);
}

#[cfg(windows)]
mod desktop;

#[test]
fn seeded_route_opens_at_its_url_and_uses_the_app_router() {
    let plan = contract::compile(include_str!(
        "../../../apps/web-fixture/routes/links/app.contract"
    ))
    .unwrap();
    let program = exact_windows::Program::decode(&plan.encode(), "/items/a").unwrap();
    let mut display = Display::open(&program, (640, 480), 96, || {}).unwrap();
    display.dispatch(Expose, |f, _| Ok(f)).unwrap();
    assert_eq!(display.host.text("heading").as_deref(), Some("Item"));
    assert_eq!(display.host.url(), "/items/a");
    let id = display.host.find("about-link").unwrap();
    let controls = &display.host.presented().unwrap().controls;
    let about = controls
        .iter()
        .find(|c| c.node == id)
        .unwrap_or_else(|| panic!("missing {id} in {controls:?}"))
        .rect;
    let (x, y) = (about.x + 2, about.y + 2);
    for input in [Down(x, y), Up(x, y)] {
        display.dispatch(input, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(display.host.text("heading").as_deref(), Some("About"));
    display
        .dispatch(Stroke("BrowserBack", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(display.host.text("heading").as_deref(), Some("Item"));
    assert_eq!(display.host.url(), "/items/a");
}

#[test]
fn seeded_input_from_another_window_cannot_change_the_tally() {
    let mut first = boot();
    let mut other = boot();
    first.dispatch(Expose, |f, _| Ok(f)).unwrap();
    other.dispatch(Expose, |f, _| Ok(f)).unwrap();
    let at = first.host.presented().unwrap().controls[0].rect;
    let (x, y) = (at.x + 4, at.y + 4);
    let targets = first.targets();
    for input in [Down(x, y), Up(x, y)] {
        other.deliver(targets.capture(input), |f, _| Ok(f)).unwrap();
    }
    assert_eq!(other.host.text("total").as_deref(), Some("Total: 0"));
}

#[test]
fn seeded_two_sessions_share_the_app_and_keep_navigation_local() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let plan = contract::compile(include_str!(
        "../../../apps/web-fixture/routes/links/app.contract"
    ))
    .unwrap();
    let program = exact_windows::Program::decode(&plan.encode(), "/").unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let observed = wakes.clone();
    let mut a = Display::open(&program, (640, 480), 96, || {}).unwrap();
    let mut b = Display::open(&program, (480, 300), 96, move || {
        observed.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    for window in [&mut a, &mut b] {
        window.dispatch(Expose, |f, _| Ok(f)).unwrap();
    }
    let app = program.app();
    assert_eq!(app.window_count(), 2);
    let first = a.host.snapshot().header.session;
    assert_ne!(first, b.host.snapshot().header.session);
    a.host.press(a.host.find("about-link").unwrap()).unwrap();
    a.dispatch(Tick, |f, _| Ok(f)).unwrap();
    assert_eq!(a.host.url(), "/about");
    assert_eq!(b.host.url(), "/");
    assert_eq!(wakes.load(Ordering::Relaxed), 0);
    app.set_app_scheme(first, 2);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    drop(b);
    assert_eq!(app.window_count(), 1);
    app.set_app_scheme(first, 1);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    a.dispatch(Stroke("BrowserBack", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(a.host.url(), "/");
    drop(a);
    assert_eq!(app.window_count(), 0);
}

#[test]
fn reading_list_bookmark_follows_the_article_until_the_session_ends() {
    let bytes = contract::compile(include_str!("reading-list.contract"))
        .unwrap()
        .encode();
    let start = || {
        let program = exact_windows::Program::decode(&bytes, "/read/navigation").unwrap();
        let mut display = Display::open(&program, (640, 480), 96, || {}).unwrap();
        display.dispatch(Expose, |f, _| Ok(f)).unwrap();
        display
    };
    fn click(display: &mut Display, name: &str) {
        let node = display
            .host
            .find(name)
            .unwrap_or_else(|| panic!("no {name}"));
        let control = display
            .host
            .presented()
            .unwrap()
            .controls
            .iter()
            .find(|c| c.node == node)
            .unwrap();
        let rect = control.rect;
        let (x, y) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
        assert!((0..640).contains(&x) && (0..480).contains(&y));
        for event in [Down(x, y), Up(x, y)] {
            display.dispatch(event, |f, _| Ok(f)).unwrap();
        }
    }
    let mut display = start();
    assert_eq!(
        display.host.text("heading").as_deref(),
        Some("Navigate by keyboard")
    );
    click(&mut display, "bookmark");
    click(&mut display, "home");
    assert_eq!(display.host.url(), "/");
    click(&mut display, "scale");
    assert_eq!(
        display.host.text("status").as_deref(),
        Some("No bookmark on this page")
    );
    click(&mut display, "home");
    click(&mut display, "navigation");
    assert_eq!(
        display.host.text("status").as_deref(),
        Some("Saved for this session")
    );
    drop(display);
    assert_eq!(
        start().host.text("status").as_deref(),
        Some("No bookmark on this page")
    );
}

#[test]
fn seeded_dirty_spare_and_failed_resize_preserve_the_displayed_frame() {
    use exact_windows::dispatch_reusing;
    let mut host = boot().host;
    let mut spare = vec![0x1234_5678; 320 * 240];
    let initial = spare.as_ptr();
    dispatch_reusing(&mut host, Expose, &mut spare, Ok).unwrap();
    let first = host.presented().unwrap();
    assert_eq!(first.frame.pixels.as_ptr(), initial);
    assert_eq!(first.frame, host.stage().frame);
    assert!(spare.is_empty());

    dispatch_reusing(&mut host, Size(384, 258), &mut spare, Ok).unwrap();
    assert_eq!(spare.as_ptr(), initial);
    spare.fill(0x1234_5678);
    dispatch_reusing(&mut host, Size(279, 233), &mut spare, Ok).unwrap();
    let shown = host.presented().unwrap().clone();
    assert_eq!(host.presented().unwrap().frame.pixels.as_ptr(), initial);
    assert_eq!(shown.frame, host.stage().frame);
    assert_eq!(shown.controls, host.stage().controls);
    let failed = dispatch_reusing(&mut host, Size(501, 320), &mut spare, |_| {
        Err("lost surface".into())
    });
    assert_eq!(failed.unwrap_err(), "lost surface");
    assert!(host.stale());
    assert_eq!(host.presented().unwrap().frame, shown.frame);
    assert_eq!(host.presented().unwrap().controls, shown.controls);
    dispatch_reusing(&mut host, Tick, &mut spare, Ok).unwrap();
    assert_eq!(host.presented().unwrap().frame, host.stage().frame);
}

#[test]
fn seeded_large_spare_is_released_when_the_window_shrinks() {
    use exact_windows::dispatch_reusing;
    let mut host = boot().host;
    let mut spare = Vec::new();
    dispatch_reusing(&mut host, Size(2048, 1025), &mut spare, Ok).unwrap();
    dispatch_reusing(&mut host, Size(320, 240), &mut spare, Ok).unwrap();
    assert_eq!(spare.capacity(), 0);
}

#[cfg(feature = "script")]
#[test]
fn seeded_script_checks_exports_and_wakes_a_display_for_typed_results() {
    use exact_windows::{Answer, Calls, Script, Sources};
    use std::{sync::mpsc, time::Duration};
    struct App(Script);
    impl Sources for App {
        const NAMES: &'static [&'static str] = &["total"];
    }
    impl Calls for App {
        fn call(&mut self, name: &str, args: &[exact_plan::Value], answer: Answer) {
            self.0.call(name, args, answer);
        }
    }
    let source = r#"component App:
  resource amount = total(6, 7) as shape number
  view:
    text `Total: ${amount}` testId="result"
"#;
    let plan = contract::compile(source).unwrap();
    let module = |s| {
        exact_js_ibex_compile::compile_module("app.ts", s)
            .unwrap()
            .bytes
    };
    let valid = module("export function total(n: number, price: number) { return n * price }");
    assert!(Script::verified(&plan, vec![1, 2, 3], &[]).is_err());
    assert!(Script::verified(&plan, module("export function wrong() {return 42}"), &[]).is_err());
    assert!(Script::verified(&plan, valid.clone(), &["unknown".into()]).is_err());
    assert!(Display::boot(plan.clone(), (420, 320), 96).is_err());
    let app = App(Script::verified(&plan, valid, &[]).unwrap());
    let (send, recv) = mpsc::channel();
    let mut display = Display::with_calls(plan, app, (420, 320), 96, move || {
        let _ = send.send(());
    })
    .unwrap();
    display.dispatch(Expose, |frame, _| Ok(frame)).unwrap();
    while display.host.unanswered() != 0 {
        recv.recv_timeout(Duration::from_secs(10)).unwrap();
        display.dispatch(Tick, |frame, _| Ok(frame)).unwrap();
    }
    assert_eq!(display.host.text("result").as_deref(), Some("Total: 42"));
}

#[test]
fn seeded_keydown_can_suppress_the_default_without_enabling_other_commands() {
    let src = r#"component App:
  state count = 0
  action handle(key: string):
    if key == "Enter":
      count = count + 1
      preventDefault()
  action increment:
    count = count + 10
  view:
    column keydown=handle:
      text `${count}` testId="total"
      button "Increment" press=increment
"#;
    let compile = |body: &str| contract::compile(&src.replace("preventDefault()", body)).unwrap();
    for (body, expected) in [("preventDefault()", "1"), ("", "11")] {
        let mut display = Display::boot(compile(body), (320, 240), 96).unwrap();
        for input in [
            Expose,
            Stroke("Tab", Held::default(), false),
            Stroke("Enter", Held::default(), false),
        ] {
            display.dispatch(input, |f, _| Ok(f)).unwrap();
        }
        assert_eq!(display.host.text("total").as_deref(), Some(expected));
    }
    refused(compile("preventDefault()\n      focus()"), "focus");
    refused(compile("focus(\"total\")\n      blur()"), "blur");
}

#[cfg(feature = "copy-text")]
#[test]
fn seeded_a_loose_or_ungranted_plan_cannot_copy() {
    let plan = contract::compile(
        r#"component App:
  action copy:
    copyText("test")
  view:
    button "Copy" press=copy
"#,
    )
    .unwrap();
    refused(plan.clone(), "copyText");
    struct Ungranted;
    impl exact_windows::Calls for Ungranted {
        fn call(&mut self, _: &str, _: &[exact_plan::Value], _: exact_windows::Answer) {
            panic!("no app sources")
        }
    }
    impl exact_windows::Sources for Ungranted {
        const NAMES: &'static [&'static str] = &[];
        const MANIFEST: Option<&'static str> = Some(r#"{"grants":[]}"#);
    }
    let error = Display::with_calls(plan, Ungranted, (320, 240), 96, || {})
        .err()
        .unwrap();
    assert!(error.contains("clipboard.write"), "{error}");
}

#[cfg(feature = "copy-text")]
#[path = "../src/win32/copies.rs"]
mod copies;

#[cfg(feature = "copy-text")]
#[test]
fn seeded_delayed_copy_dies_on_focus_loss_and_never_replaces_an_earlier_write() {
    let mut copies = copies::Pending::default();
    let first = copies.interval();
    assert!(!copies.queue(None, "no press", || true));
    assert!(!copies.queue(Some(first), "no wake", || false));
    assert!(copies.queue(Some(first), "early", || true));
    copies.cancel();
    assert!(!copies.queue(Some(first), "late", || true));
    assert!(copies.take().is_none());
    let next = Some(copies.interval());
    assert!(!copies.queue(next, &"a".repeat(65537), || true));
    for i in 0..16 {
        assert!(copies.queue(next, &i.to_string(), || true));
    }
    assert!(!copies.queue(next, "overflow", || true));
    for i in 0..16 {
        assert_eq!(copies.take(), Some(i.to_string()));
    }
    assert!(copies.take().is_none());
}

#[cfg(feature = "fields")]
mod entry {
    use super::*;

    struct App;
    impl exact_windows::Calls for App {
        fn call(&mut self, _: &str, _: &[exact_plan::Value], _: exact_windows::Answer) {
            panic!("no application calls")
        }
    }
    impl exact_windows::Sources for App {
        const NAMES: &'static [&'static str] = &[];
        const SINGLE_INPUT: bool = true;
    }
    const SOURCE: &str = r#"component App:
  state query = ""
  action update(value: string):
    query = value
  view:
    column height="100%":
      input value=query input=update placeholder="Filter" aria-label="Filter" maxlength=80 inputmode="search" height=38
      text query testId="result"
      list virtualized=true estimated-item-height=32 flex=1:
        for item in ["Tea", "海🦊", "海"].filter(x => x.includes(query)) key=item:
          text item height=32 testId=item
"#;
    #[test]
    fn seeded_input_error_names_the_field_and_assignment_order() {
        let source = SOURCE
            .replace("  action update", "  state row = 1\n  action update")
            .replace("query = value", "row = 0\n    query = value");
        let plan = contract::compile(&source).unwrap();
        let error = Display::with_calls(plan, App, (360, 200), 96, || {})
            .err()
            .expect("accepted a reset before the input assignment");
        assert!(
            error.contains("query") && error.contains("first"),
            "{error}"
        );
        let corrected = source.replace("row = 0\n    query = value", "query = value\n    row = 0");
        let plan = contract::compile(&corrected).unwrap();
        Display::with_calls(plan, App, (360, 200), 96, || {}).unwrap();
    }
    #[test]
    fn seeded_textarea_preserves_rows_and_rejects_invalid_replacements() {
        let source = SOURCE.replace("input value", "textarea value");
        let plan = contract::compile(&source).unwrap();
        let mut display = Display::with_calls(plan, App, (360, 200), 96, || {}).unwrap();
        let show = |f, _| Ok(f);
        display.dispatch(Expose, show).unwrap();
        let (face, shown) = display.input_face().unwrap();
        assert!(face.multiline);
        let targets = display.targets();
        let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
        let edit = draft.replace(0..0, "青\t3\n🦊\t4").unwrap().unwrap();
        for text in ["\0".to_owned(), "\r".to_owned(), "🦊".repeat(41)] {
            let mut invalid = edit.clone();
            invalid.inserted = text;
            assert!(display.deliver(targets.edit(invalid), show).is_err());
            assert_eq!(display.host.field_text(face.field.node), "");
        }
        display.deliver(targets.edit(edit), show).unwrap();
        assert_eq!(display.host.field_text(face.field.node), "青\t3\n🦊\t4");
        let edit = draft.replace(3..4, "\n茶\n").unwrap().unwrap();
        display.deliver(targets.edit(edit), show).unwrap();
        assert_eq!(display.host.field_text(face.field.node), "青\t3\n茶\n🦊\t4");
    }

    #[test]
    fn seeded_persistent_input_rejects_other_writers_and_unstable_mounts() {
        let input = SOURCE.lines().find(|s| s.contains("input value")).unwrap();
        for invalid in [
            SOURCE.replace("input value", "textarea value").replace(
                "state query = \"\"",
                "state base = \"sea\"\n  state query = base.toLowerCase()",
            ),
            SOURCE.replace("query = value", "query = value.toLowerCase()"),
            SOURCE.replace("query = value", "query = value\n    query = \"other\""),
            SOURCE
                .replace("  action update", "  state row = 0\n  action update")
                .replace("query = value", "query = value\n    row = value.length"),
            SOURCE
                .replace(
                    "  action update",
                    "  state row = 1 persist\n  action update",
                )
                .replace("query = value", "query = value\n    row = 0"),
            SOURCE.replace("maxlength=80", "maxlength=4097"),
            SOURCE.replace("maxlength=80", ""),
            SOURCE.replace("input=update", "readonly=true"),
            SOURCE.replace(input, &format!("{input}\n{input}")),
            SOURCE.replace(input, &format!("      if query == \"\":\n  {input}")),
            SOURCE
                .replace("  view:", "  action reset:\n    query = \"\"\n  view:")
                .replace(
                    "      text query",
                    "      button \"Reset\" press=reset\n      text query",
                ),
            SOURCE.replace(
                "      text query",
                "      button \"Reset\" press=update(\"\")\n      text query",
            ),
        ] {
            let plan = contract::compile(&invalid).unwrap();
            assert!(
                Display::with_calls(plan, App, (360, 200), 96, || {}).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn seeded_persistent_input_keeps_one_draft_while_results_change() {
        let plan = contract::compile(SOURCE).unwrap();
        assert!(Display::boot(plan.clone(), (360, 200), 96).is_err());
        let mut display = Display::with_calls(plan, App, (360, 200), 96, || {}).unwrap();
        display.dispatch(Expose, |f, _| Ok(f)).unwrap();
        assert!(display.host.find("Tea").is_some());
        let (face, shown) = display.input_face().unwrap();
        assert_eq!(face.label, "Filter");
        assert!(face.area.w > 20);
        display
            .dispatch(Stroke("Tab", Held::default(), false), |f, _| Ok(f))
            .unwrap();
        assert_eq!(display.host.focus(), Some(face.field.node));
        display
            .dispatch(Stroke("x", Held::default(), false), |f, _| Ok(f))
            .unwrap();
        assert_eq!(display.host.field_text(face.field.node), "");
        let targets = display.targets();
        let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
        let first = draft.replace(0..0, "海").unwrap().unwrap();
        let second = draft.replace(1..1, "🦊").unwrap().unwrap();
        let show = |f, _| Ok(f);
        let mut foreign = first.clone();
        foreign.field.generation += 1;
        display.deliver(targets.edit(foreign), show).unwrap();
        for displayed in [0, u64::MAX] {
            let mut unseen = first.clone();
            unseen.displayed = displayed;
            display.deliver(targets.edit(unseen), show).unwrap();
        }
        display
            .deliver(exact_windows::Targets::default().edit(first.clone()), show)
            .unwrap();
        assert!(display.host.find("Tea").is_some());
        assert!(display.deliver(targets.edit(second.clone()), show).is_err());
        display.deliver(targets.edit(first), show).unwrap();
        assert!(display.host.find("Tea").is_none());
        assert!(display.host.find("海").is_some());
        display.deliver(targets.edit(second), show).unwrap();
        assert!(display.host.find("海").is_none());
        assert!(display.host.find("海🦊").is_some());
        let (again, now) = display.input_face().unwrap();
        assert!(now > shown);
        assert_eq!(again.field, face.field);
        assert_eq!(&*again.initial, "");
        assert_eq!(display.host.text("result").as_deref(), Some("海🦊"));
        let clear = draft.replace(0..3, "").unwrap().unwrap();
        let mut too_long = clear.clone();
        too_long.inserted = "🦊".repeat(41);
        assert!(display.deliver(targets.edit(too_long), show).is_err());
        for (span, text) in [(1..2, ""), (0..3, "a\nb"), (0..4, "")] {
            let mut wrong = clear.clone();
            wrong.replaced = span;
            wrong.inserted = text.into();
            assert!(display.deliver(targets.edit(wrong), show).is_err());
        }
        display.deliver(targets.edit(clear), show).unwrap();
        assert!(display.host.find("Tea").is_some());
    }
}
