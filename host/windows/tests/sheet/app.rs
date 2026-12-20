use super::*;
use exact_windows::{Display, Held, Input};
use std::{sync::mpsc, time::Duration};

fn open(text: &str) -> Display<Table> {
    let plan = plan().unwrap();
    let calls = Table::new(&plan, text.to_owned()).unwrap();
    let (tx, rx) = mpsc::channel();
    let mut display = Display::with_calls(plan, calls, (640, 480), 96, move || {
        let _ = tx.send(());
    })
    .unwrap();
    let show = |frame, _| Ok(frame);
    display.dispatch(Input::Expose, show).unwrap();
    while display.host.unanswered() != 0 {
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        display.dispatch(Input::Tick, show).unwrap();
    }
    assert!(display.host.find("failed").is_none(), "calculation failed");
    display
}

#[test]
fn seeded_sheet_calculates_a_table_and_navigates_without_editing() {
    let mut display = open("Tea\t3\t2.50\t=B1*C1\nBread\t4\t3\t=B2*C2\nTotal\t\t\t=SUM(D1:D2)");
    let show = |f, _| Ok(f);
    assert_eq!(display.host.text("value-D3").as_deref(), Some("19.5"));
    for name in [
        "ArrowDown",
        "ArrowDown",
        "ArrowRight",
        "ArrowRight",
        "ArrowRight",
    ] {
        display
            .dispatch(Input::Stroke(name, Held::default(), false), show)
            .unwrap();
    }
    assert_eq!(display.host.text("address").as_deref(), Some("D3"));
    assert_eq!(
        display.host.text("expression").as_deref(),
        Some("=SUM(D1:D2)")
    );
    display
        .dispatch(Input::Stroke("F5", Held::default(), false), show)
        .unwrap();
    assert_eq!(
        display.host.text("value-D3").as_deref(),
        Some("=SUM(D1:D2)")
    );
}

#[test]
fn seeded_sheet_retains_error_cells_and_rejects_invalid_tables() {
    let display = open("\u{feff}=B1\t=A1\t=1/0\t=2+3*4\t=(2+3)*4\t=0.1+0.2\r\n=ZZ9\t=2+\t=F2*3\t=SUM(D1:E1)\t  \t茶\r\n");
    for (address, expected) in [
        ("A1", "#CYCLE!"),
        ("B1", "#CYCLE!"),
        ("C1", "#DIV/0!"),
        ("D1", "14"),
        ("E1", "20"),
        ("F1", "0.3"),
        ("A2", "#REF!"),
        ("B2", "#ERROR!"),
        ("C2", "#VALUE!"),
        ("D2", "34"),
        ("F2", "茶"),
    ] {
        assert_eq!(
            display.host.text(&format!("value-{address}")).as_deref(),
            Some(expected),
            "{address}"
        );
    }
    for text in [
        "a\tb\tc\td\te\tf\tg".into(),
        "a\n".repeat(513),
        "x".repeat(257),
    ] {
        let display = open(&text);
        assert!(display.host.text("error").is_some());
        assert!(display.host.find("grid").is_none());
    }
}

#[test]
fn seeded_sheet_rejects_large_or_malformed_files() {
    let temp = tempfile::tempdir().unwrap();
    let table = temp.path().join("Sample.TSV");
    std::fs::write(&table, b"Tea\t4").unwrap();
    assert_eq!(read(&table).unwrap(), "Tea\t4");
    std::fs::write(&table, [0xff]).unwrap();
    assert!(read(&table).is_err());
    std::fs::write(&table, vec![b' '; 65537]).unwrap();
    assert!(read(&table).is_err());
}

#[test]
fn seeded_arrow_keys_keep_the_active_row_visible() {
    let mut display = open(&"Tea\t3\t2\n".repeat(512));
    let count = display.host.presented().unwrap().controls.len();
    assert!(count < 128);
    for _ in 0..16 {
        display
            .dispatch(
                Input::Stroke("ArrowDown", Held::default(), false),
                |f, _| Ok(f),
            )
            .unwrap();
    }
    for (key, address) in [("", "A17"), ("End", "C512"), ("Home", "A1")] {
        if !key.is_empty() {
            display
                .dispatch(Input::Stroke(key, Held::default(), false), |f, _| Ok(f))
                .unwrap();
        }
        assert_eq!(display.host.text("address").as_deref(), Some(address));
        let node = display.host.find(address).expect(address);
        let shown = display.host.presented().unwrap();
        assert!(
            shown.controls.iter().any(|c| c.node == node
                && c.rect.y >= c.clip.y
                && c.rect.y + c.rect.h <= c.clip.y + c.clip.h),
            "{address}"
        );
    }
}

fn click(display: &mut Display<Table>, id: &str) {
    let cell = display.host.find(id).unwrap();
    let clicked = display
        .host
        .presented()
        .unwrap()
        .controls
        .iter()
        .find(|control| control.node == cell)
        .unwrap()
        .rect;
    let (x, y) = (clicked.x + 8, clicked.y + 8);
    for event in [Input::Down(x, y), Input::Up(x, y)] {
        display.dispatch(event, |frame, _| Ok(frame)).unwrap();
    }
}

#[test]
fn seeded_enter_after_moving_keeps_the_new_cell() {
    let mut display = open("Tea\t2\nBread\t3\nTotal\t5");
    click(&mut display, "B2");
    assert_eq!(display.host.text("address").as_deref(), Some("B2"));
    for (key, expected) in [
        ("ArrowUp", "B1"),
        ("Enter", "B1"),
        ("End", "B3"),
        (" ", "B3"),
        ("Home", "A1"),
    ] {
        display
            .dispatch(Input::Stroke(key, Held::default(), false), |frame, _| {
                Ok(frame)
            })
            .unwrap();
        assert_eq!(
            display.host.text("address").as_deref(),
            Some(expected),
            "{key}"
        );
    }
    for stop in ["selection", "copy", "toggle", "selection"] {
        assert_eq!(display.host.focus(), Some(display.host.find(stop).unwrap()));
        display
            .dispatch(Input::Stroke("Tab", Held::default(), false), |f, _| Ok(f))
            .unwrap();
    }
}

#[test]
fn seeded_copy_uses_the_displayed_cell_and_ignores_repeat() {
    use std::{cell::RefCell, rc::Rc};
    let mut display = open("茶🦊\t=A2*3\n2\t");
    let writes = Rc::new(RefCell::new(Vec::new()));
    let captured = writes.clone();
    display
        .host
        .on_copy(move |text| captured.borrow_mut().push(text.to_owned()));
    let control = Held {
        control: true,
        ..Default::default()
    };
    let key = |name| Input::Stroke(name, Held::default(), false);
    let copy = Input::Stroke("c", control, false);
    let stale = display.targets().capture(copy);
    for event in [
        copy,
        Input::Stroke("c", control, true),
        key("ArrowRight"),
        copy,
        key("F5"),
        copy,
        key("End"),
        copy,
    ] {
        display.dispatch(event, |frame, _| Ok(frame)).unwrap();
    }
    display.deliver(stale, |frame, _| Ok(frame)).unwrap();
    click(&mut display, "B1");
    click(&mut display, "copy");
    assert_eq!(*writes.borrow(), ["茶🦊", "6", "=A2*3", "", "=A2*3"]);
}
