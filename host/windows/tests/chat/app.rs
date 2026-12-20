use super::*;
use exact_windows::{Display, Held, Input};
use std::{sync::mpsc, time::Duration};

fn open(input: &str) -> Display<History> {
    let plan = plan().unwrap();
    let history = History::new(&plan, input.to_owned()).unwrap();
    let (tx, rx) = mpsc::channel();
    let mut window = Display::with_calls(plan, history, (640, 480), 96, move || {
        let _ = tx.send(());
    })
    .unwrap();
    window.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
    while window.host.unanswered() != 0 {
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        window.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    }
    assert!(
        window.host.find("failed").is_none(),
        "history failed to load"
    );
    window
}

#[test]
fn seeded_contract_history_preserves_messages_and_keyboard_selection() {
    let entries = (0..1200)
        .map(|i| {
            let role = if i % 2 == 0 { "user" } else { "assistant" };
            serde_json::json!({"role": role, "content": format!("海 {i}\n🥭")})
        })
        .collect::<Vec<_>>();
    let mut app = open(&serde_json::json!({"messages": entries}).to_string());
    assert_eq!(app.host.text("body").as_deref(), Some("海 0\n🥭"));
    assert!(app.host.presented().unwrap().controls.len() < 40);
    for (key, index) in [
        ("ArrowDown", 1),
        ("End", 1199),
        ("ArrowUp", 1198),
        ("Home", 0),
    ] {
        app.dispatch(Input::Stroke(key, Held::default(), false), |f, _| Ok(f))
            .unwrap();
        assert_eq!(app.host.text("body"), Some(format!("海 {index}\n🥭")));
        assert_eq!(
            app.host.text("author").as_deref(),
            Some(if index % 2 == 0 { "You" } else { "Assistant" })
        );
        visible(&app, index);
    }
    app.dispatch(Input::Stroke("End", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    app.dispatch(Input::Stroke("F5", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(app.host.text("body").as_deref(), Some("海 1\n🥭"));
    visible(&app, 0);
    app.dispatch(
        Input::Stroke("ArrowDown", Held::default(), false),
        |f, _| Ok(f),
    )
    .unwrap();
    assert_eq!(app.host.text("body").as_deref(), Some("海 3\n🥭"));
    visible(&app, 1);
    let (tx, rx) = mpsc::channel();
    app.host
        .on_copy(move |text| tx.send(text.to_owned()).unwrap());
    let ctrl = Held {
        control: true,
        ..Held::default()
    };
    app.dispatch(Input::Stroke("c", ctrl, false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(rx.try_recv().unwrap(), "海 3\n🥭");
}

#[test]
fn seeded_history_bounds_the_conversation_and_keeps_text_intact() {
    let item = serde_json::json!({"role":"user","content":"Open"});
    let mut rows = vec![item; 4096];
    let document = |rows: &[serde_json::Value]| serde_json::json!({"messages": rows}).to_string();
    let mut app = open(&document(&rows));
    app.dispatch(Input::Stroke("End", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    visible(&app, 4095);
    rows.push(rows[0].clone());
    assert!(open(&document(&rows)).host.find("error").is_some());
    for text in ["x".repeat(16385), "bad\0text".into()] {
        let oversized = serde_json::json!({"messages":[{"role":"user","content":text}]});
        assert!(open(&oversized.to_string()).host.find("error").is_some());
    }
}

fn visible(app: &Display<History>, index: usize) {
    let node = app
        .host
        .find(&format!("choose-{index}"))
        .unwrap_or_else(|| {
            panic!(
                "active message {index} missing at {:?}",
                app.host.text("position")
            )
        });
    assert!(
        app.host
            .presented()
            .unwrap()
            .controls
            .iter()
            .any(|c| c.node == node
                && c.rect.y >= c.clip.y
                && c.rect.y + c.rect.h <= c.clip.y + c.clip.h),
        "hidden message {index}"
    );
}

#[test]
fn seeded_refuse_incomplete_or_non_text_conversations() {
    for input in [
        "invalid",
        "{}",
        r#"{"messages":[]}"#,
        r#"{"messages":[{"role":"user","content":"ok"},{"role":"agent","content":"unknown"}]}"#,
        r#"{"messages":[{"role":"user","content":"ok","images":["photo"]}]}"#,
        r#"{"messages":[{"role":"assistant","content":[{"type":"image_url"}]}]}"#,
    ] {
        assert!(open(input).host.find("error").is_some(), "{input}");
    }
}
