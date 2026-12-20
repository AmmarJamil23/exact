#![cfg(feature = "loopback")]

use exact_windows::{Display, Held, Input, LocalGet, Program};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

const UI: &str = include_str!("../../../apps/local-chat/app.contract");
const ORIGIN: &str = "http://127.0.0.1:11434";

fn service(origin: &str) -> LocalGet {
    LocalGet {
        url: format!("{origin}/api/tags"),
        manifest: format!(r#"{{"grants":["net.fetch {origin}"]}}"#),
    }
}

#[test]
fn seeded_only_the_declared_origin_and_path_can_connect() {
    let plan = contract::compile(UI).unwrap();
    let refused =
        |endpoint| Display::with_calls(plan.clone(), endpoint, (440, 360), 96, || {}).is_err();
    assert!(refused(service("http://127.0.0.1:1")));
    for url in [
        "http://localhost:11434/api/tags",
        "http://127.0.0.1:0/api/tags",
        "http://user@127.0.0.1:11434/api/tags",
        "http://127.0.0.1:11434/api/tags?q=x",
        "http://127.0.0.1:11434/api/tags#fragment",
        "http://127.0.0.1:11434/api/../tags",
    ] {
        assert!(display::Loopback::origin(url).is_err(), "{url}");
    }
    assert!(refused(LocalGet {
        url: format!("{ORIGIN}/api/chat"),
        ..service(ORIGIN)
    }));
    for manifest in ["{}", r#"{"grants":["net.fetch http:"]}"#] {
        assert!(refused(LocalGet {
            manifest: manifest.into(),
            ..service(ORIGIN)
        }));
    }
}

#[test]
fn seeded_key_handler_cannot_spend_a_press() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let key_handler = r#"  action key(k: string, event: KeyboardEvent):
    if k == "F5":
      connect()
  view:
    column keydown=key "#;
    let source = UI
        .replace(ORIGIN, &origin)
        .replace("  view:\n    column ", key_handler);
    let plan = contract::compile(&source).unwrap();
    let mut window = Display::with_calls(plan, service(&origin), (440, 360), 96, || {}).unwrap();
    window.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
    window
        .dispatch(Input::Stroke("F5", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    assert!(window.host.find("failed").is_some());
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

fn receive(listener: &TcpListener) -> std::net::TcpStream {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let peer = loop {
        assert!(std::time::Instant::now() < deadline, "missing connection");
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::yield_now(),
            Err(e) => panic!("{e}"),
        }
    };
    peer.set_nonblocking(false).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    peer.set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let request = BufReader::new(&peer)
        .lines()
        .map(Result::unwrap)
        .take_while(|s| !s.is_empty())
        .collect::<Vec<_>>();
    assert_eq!(request[0], "GET /api/tags HTTP/1.1");
    peer
}

#[test]
fn seeded_loopback_requires_a_press_and_refuses_a_redirect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let plan = contract::compile(&UI.replace(ORIGIN, &origin)).unwrap();
    assert!(Program::admit(plan.clone(), "/").is_err());
    let (tx, rx) = mpsc::channel();
    let local = service(&origin);
    let mut display = Display::with_calls(plan, local, (440, 360), 96, move || {
        let _ = tx.send(());
    })
    .unwrap();
    let mut input = |i| display.dispatch(i, |frame, _| Ok(frame)).unwrap();
    input(Input::Expose);
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    input(Input::Stroke("Tab", Held::default(), false));
    let large = format!(r#"{{"models":[]{}}}"#, " ".repeat(8 << 20));
    for (response, expected) in [
        (
            format!("200 OK\r\nContent-Length: {}\r\n\r\n{large}", large.len()),
            "failed",
        ),
        (
            format!("302 Found\r\nLocation: {origin}/other\r\nContent-Length: 0\r\n\r\n"),
            "failed",
        ),
        (
            String::from(
                "200 OK\r\nContent-Type: application/json\r\n\r\n{\"models\":[{\"name\":\"one\",\"size\":1500000000,\"details\":{} }]}",
            ),
            "count",
        ),
    ] {
        display
            .dispatch(Input::Stroke("Enter", Held::default(), false), |f, _| Ok(f))
            .unwrap();
        let mut peer = receive(&listener);
        if let Err(e) = write!(peer, "HTTP/1.1 {response}") {
            assert!(response.len() > 8 << 20 && matches!(e.kind(), std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted), "{e}");
        }
        drop(peer);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        display.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
        assert!(display.host.find(expected).is_some(), "missing {expected}");
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
    assert_eq!(display.host.text("count").as_deref(), Some("1"));
    assert_eq!(display.host.text("name-0").as_deref(), Some("one"));
    assert_eq!(display.host.text("size-0").as_deref(), Some("1.5 GB"));

    display
        .dispatch(Input::Stroke("Enter", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    let mut peer = receive(&listener);
    peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n{")
        .unwrap();
    drop(display);
    match peer.read(&mut [0]) {
        Ok(0) => (),
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => (),
        result => panic!("closing the window left the read open: {result:?}"),
    }
}
