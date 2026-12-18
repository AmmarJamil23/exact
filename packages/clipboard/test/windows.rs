use super::*;

#[test]
fn item_refusals_and_text_preserve_the_clipboard_contract() {
    let no_file = |_: &str| Err(refused("NotFoundError", "missing"));
    for (name, args, error) in [
        ("write", json!({"data": {}}), "TypeError"),
        ("write", json!({"data": [{}]}), "TypeError"),
        ("write", json!({"data": [null]}), "TypeError"),
        (
            "write",
            json!({"data": [{"text/plain":"a"}, {"text/plain":"b"}]}),
            "NotAllowedError",
        ),
        (
            "write",
            json!({"data": [{"text/html":"a"}]}),
            "NotAllowedError",
        ),
        ("write", json!({"data": [{"text/plain":3}]}), "TypeError"),
        ("writeText", json!({"data": 3}), "TypeError"),
        ("write", json!({"data": [{"image/png":3}]}), "TypeError"),
        (
            "writeText",
            json!({"data": "x".repeat(1024 * 1024 + 1)}),
            "DataError",
        ),
        (
            "write",
            json!({"data": [{"image/png":{"base64":"AAAA"}}]}),
            "NotSupportedError",
        ),
        (
            "write",
            json!({"data": [{"image/png":"file:/other"}]}),
            "TypeError",
        ),
        (
            "write",
            json!({"data": [{"image/png":"app:/tmp/missing"}]}),
            "NotFoundError",
        ),
    ] {
        assert_eq!(
            prepare(name, &args, no_file).err().unwrap().0,
            error,
            "{name} {args}"
        );
    }
    let text = prepare("writeText", &json!({"data":"café 🦀"}), no_file).unwrap();
    assert_eq!(text.text.as_deref(), Some("café 🦀"));
    exact_windows::clipboard::write(text, true).unwrap();
    let rich = json!({"data": [{"text/html": "<b>note</b>", "text/plain": "note"}]});
    assert_eq!(
        prepare("write", &rich, no_file).err().unwrap(),
        (
            "NotAllowedError",
            "Type text/html not supported on write.".into()
        )
    );
    let empty = prepare("write", &json!({"data":[]}), no_file).unwrap();
    exact_windows::clipboard::write(empty, true).unwrap();
    crate::clipboard::PRIVATE.with(|b| assert_eq!(b.borrow().text.as_deref(), Some("café 🦀")));
}

#[test]
fn path_image_and_text_land_together_and_failed_preparation_leaves_them() {
    let dir = std::env::temp_dir().join(format!("exact-clipboard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("image.png");
    {
        let file = std::fs::File::create(&path).unwrap();
        let mut encoder = png::Encoder::new(file, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[200, 100, 50, 128])
            .unwrap();
    }
    let open =
        |_: &str| std::fs::File::open(&path).map_err(|e| ("NotReadableError", e.to_string()));
    let args = json!({"data": [{"image/png":"app:/tmp/image.png", "text/plain":"image URL"}]});
    let both = prepare("write", &args, open).unwrap();
    assert_eq!(both.image.as_ref().unwrap().dimensions(), (1, 1));
    exact_windows::clipboard::write(both, true).unwrap();
    std::fs::write(&path, b"not a PNG").unwrap();
    assert_eq!(prepare("write", &args, open).err().unwrap().0, "DataError");
    crate::clipboard::PRIVATE.with(|b| {
        let b = b.borrow();
        assert_eq!(b.text.as_deref(), Some("image URL"));
        assert_eq!(b.image.as_ref().unwrap().dimensions(), (1, 1));
    });
    // A sparse file exercises the path bound without decoding or allocating it.
    std::fs::File::create(&path)
        .unwrap()
        .set_len(MOST_FILE + 1)
        .unwrap();
    assert_eq!(prepare("write", &args, open).err().unwrap().0, "DataError");
    // Path input is not held to the binding's 2 MiB in-memory limit.
    {
        let file = std::fs::File::create(&path).unwrap();
        let mut encoder = png::Encoder::new(file, 1024, 1024);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_compression(png::Compression::NoCompression);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&vec![255; 1024 * 1024 * 4])
            .unwrap();
    }
    assert!(std::fs::metadata(&path).unwrap().len() > 2 * 1024 * 1024);
    let large = prepare("write", &args, open).unwrap();
    assert_eq!(large.image.as_ref().unwrap().dimensions(), (1024, 1024));
    let shown = large.description(true);
    assert_eq!(shown["types"], json!(["text/plain", "image/png"]));
    assert_eq!(
        shown["platformTypes"],
        json!(["PNG", "CF_DIBV5", "CF_UNICODETEXT"])
    );
    assert_eq!(shown["image"]["sha256"].as_str().unwrap().len(), 64);
    assert_eq!(shown["pasteboard"], "memory");
    let directory =
        |_: &str| std::fs::File::open(&dir).map_err(|e| ("NotReadableError", e.to_string()));
    assert_eq!(
        prepare("write", &args, directory).err().unwrap().0,
        "NotReadableError"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn composed_package_dispatches_calls_and_refuses_non_app_origins() {
    use exact_painted::{package::Entry, presenter::PainterChoice, Presenter};
    let plan = contract::compile("component App\n  view\n    text \"Clipboard\"\n")
        .unwrap()
        .encode();
    let (mut p, error) = Presenter::boot_with(
        &plan,
        (),
        (100., 100.),
        1.,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_packages(vec![Entry::of::<Clipboard>("clipboard")]);
    for (body, expected) in [
        (
            json!({"extension":"clipboard", "send":"writeText", "origin":"tool", "args":{"data":"must not copy"}}),
            json!({"error":"NotAllowedError", "message":"person-required"}),
        ),
        (
            json!({"extension":"clipboard", "send":"writeText", "origin":"wake", "args":{"data":"must not copy"}}),
            json!({"error":"NotAllowedError", "message":"person-required"}),
        ),
        (
            json!({"extension":"clipboard", "send":"write", "args":{"data":[]}}),
            json!({"error":"NotAllowedError", "message":"person-required"}),
        ),
        (
            json!({"extension":"clipboard", "send":"write", "origin":"app", "args":{"data":[]}}),
            json!({}),
        ),
    ] {
        let (tx, rx) = std::sync::mpsc::channel();
        let reply = exact_runner::Reply::new(move |outcome| {
            if let exact_runner::Outcome::Response(r) = outcome {
                tx.send(serde_json::from_slice::<Json>(&r.body).unwrap())
                    .unwrap();
            }
        });
        p.host().runner().native_slot().handler().unwrap()(body.to_string().into_bytes(), reply);
        p.run_commands(|| ());
        assert_eq!(rx.try_recv().unwrap(), expected);
    }
    p.end_packages();
}

#[test]
fn probes_reflect_private_board_refuse_invalid_type_and_respect_origin_and_foreground() {
    const CHILD: &str = "EXACT_CLIPBOARD_PROBE_TEST";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "clipboard_package::tests::probes_reflect_private_board_refuse_invalid_type_and_respect_origin_and_foreground",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("EXACT_AGENT", "1")
            .env("EXACT_PAINTER", "cpu")
            .env("EXACT_GPU_RENDER", "0")
            .env_remove("EXACT_DEVICE")
            .env_remove("EXACT_AGENT_BIND")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    use exact_painted::{app::Config, package::Entry};
    crate::clipboard::PRIVATE.with(|board| *board.borrow_mut() = Item::default());
    let plan = contract::compile("component App\n  view\n    text \"Clipboard\"\n")
        .unwrap()
        .encode();
    let mut config = Config::from_env(&plan, r#"{"painter":"cpu"}"#);
    config.agent = true;
    config.packages = vec![Entry::of::<Clipboard>("clipboard")];
    let (mut p, error) = exact_painted::app::boot_presenter::<()>(&mut config, (100., 100.)).unwrap();
    assert!(error.is_none(), "{error:?}");
    fn call(p: &mut exact_painted::Presenter<()>, body: Json) -> Json {
        let (tx, rx) = std::sync::mpsc::channel();
        let reply = exact_runner::Reply::new(move |outcome| {
            if let exact_runner::Outcome::Response(r) = outcome {
                tx.send(serde_json::from_slice::<Json>(&r.body).unwrap())
                    .unwrap();
            }
        });
        p.host().runner().native_slot().handler().unwrap()(body.to_string().into_bytes(), reply);
        p.run_commands(|| ());
        rx.try_recv().unwrap()
    }
    let probe_has = |p: &mut exact_painted::Presenter<()>, mime: &str| {
        call(p, json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type": mime}}))
    };
    let probe_count = |p: &mut exact_painted::Presenter<()>| {
        call(p, json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}))
    };

    // Losing window activation before the package is instantiated still refuses probes.
    p.set_window_active(false);
    assert_eq!(probe_has(&mut p, "text/plain")["error"], "NotAllowedError");
    assert_eq!(probe_count(&mut p)["error"], "NotAllowedError");
    p.set_window_active(true);

    for body in [
        json!({"extension":"clipboard", "send":"has", "origin":"tool", "args":{"type":"text/plain"}}),
        json!({"extension":"clipboard", "send":"has", "origin":"wake", "args":{"type":"text/plain"}}),
        json!({"extension":"clipboard", "send":"changeCount", "args":{}}),
    ] {
        assert_eq!(
            call(&mut p, body),
            json!({"error":"NotAllowedError", "message":"person-required"})
        );
    }

    for bad in [json!({}), json!({"type": null}), json!({"type": 42}), json!({"type": true})] {
        assert_eq!(
            call(&mut p, json!({"extension":"clipboard", "send":"has", "origin":"app", "args": bad})),
            json!({"error":"TypeError", "message":"has takes a MIME type string"})
        );
    }

    assert_eq!(probe_has(&mut p, "text/plain"), json!(false));
    assert_eq!(probe_has(&mut p, "image/png"), json!(false));
    assert_eq!(probe_has(&mut p, "text/html"), json!(false));
    assert_eq!(probe_has(&mut p, "application/pdf"), json!(false));
    assert_eq!(probe_has(&mut p, ""), json!(false));

    let c0 = probe_count(&mut p).as_str().unwrap().to_owned();
    assert_eq!(probe_count(&mut p), json!(c0));

    assert_eq!(
        call(&mut p, json!({"extension":"clipboard", "send":"writeText", "origin":"app", "args":{"data":"hello"}})),
        json!({})
    );
    assert_eq!(probe_has(&mut p, "text/plain"), json!(true));
    assert_eq!(probe_has(&mut p, "image/png"), json!(false));
    assert_eq!(probe_has(&mut p, "text/html"), json!(false));
    let c1 = probe_count(&mut p).as_str().unwrap().to_owned();
    assert_ne!(c0, c1);

    // An empty write leaves the clipboard and changeCount unchanged.
    assert_eq!(
        call(&mut p, json!({"extension":"clipboard", "send":"write", "origin":"app", "args":{"data":[]}})),
        json!({})
    );
    assert_eq!(probe_count(&mut p), json!(c1));

    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255, 0, 0, 255])
        .unwrap();
    exact_windows::clipboard::write(
        Item {
            text: None,
            image: Some(Image::decode(&png).unwrap()),
        },
        true,
    )
    .unwrap();
    assert_eq!(probe_has(&mut p, "image/png"), json!(true));
    assert_eq!(probe_has(&mut p, "text/plain"), json!(false));
    let c2 = probe_count(&mut p).as_str().unwrap().to_owned();
    assert_ne!(c1, c2);

    // Losing desktop window focus refuses probes even while page.background stays false.
    p.set_window_active(false);
    exact_windows::clipboard::write(
        Item {
            text: Some("copied-elsewhere".into()),
            image: None,
        },
        true,
    )
    .unwrap();
    assert_eq!(probe_has(&mut p, "text/plain")["error"], "NotAllowedError");
    assert_eq!(probe_has(&mut p, "image/png")["error"], "NotAllowedError");
    assert_eq!(probe_count(&mut p)["error"], "NotAllowedError");
    p.set_window_active(true);
    assert_eq!(probe_has(&mut p, "text/plain"), json!(true));
    assert_eq!(probe_has(&mut p, "image/png"), json!(false));
    let c3 = probe_count(&mut p).as_str().unwrap().to_owned();
    assert_ne!(c2, c3);

    // Backgrounding the session refuses probes until foreground returns.
    assert_eq!(
        call(&mut p, json!({"extension":"clipboard", "foreground": false})),
        json!({})
    );
    assert_eq!(probe_has(&mut p, "text/plain")["error"], "NotAllowedError");
    assert_eq!(probe_count(&mut p)["error"], "NotAllowedError");
    assert_eq!(
        call(&mut p, json!({"extension":"clipboard", "foreground": true})),
        json!({})
    );
    assert_eq!(probe_has(&mut p, "text/plain"), json!(true));
    assert_eq!(probe_count(&mut p), json!(c3));

    p.end_packages();
    crate::clipboard::PRIVATE.with(|board| *board.borrow_mut() = Item::default());
}

#[test]
fn real_probes_without_a_live_foreground_window_are_refused() {
    const CHILD: &str = "EXACT_CLIPBOARD_REAL_PROBE_TEST";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "clipboard_package::tests::real_probes_without_a_live_foreground_window_are_refused",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("EXACT_AGENT", "1")
            .env("EXACT_AGENT_BIND", "clipboard")
            .env("EXACT_PAINTER", "cpu")
            .env("EXACT_GPU_RENDER", "0")
            .env_remove("EXACT_DEVICE")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    use exact_painted::{app::Config, package::Entry};
    use std::sync::atomic::{AtomicUsize, Ordering};
    assert!(!exact_windows::clipboard::probe_allowed(false));
    let plan = contract::compile("component App\n  view\n    text \"Clipboard\"\n")
        .unwrap()
        .encode();
    let mut config = Config::from_env(&plan, r#"{"painter":"cpu"}"#);
    config.agent = true;
    config.packages = vec![Entry::of::<Clipboard>("clipboard")];
    let (mut p, err) = exact_painted::app::boot_presenter::<()>(&mut config, (100., 100.)).unwrap();
    assert!(err.is_none(), "{err:?}");
    let call = |p: &mut exact_painted::Presenter<()>, body: Json| -> Json {
        let (tx, rx) = std::sync::mpsc::channel();
        let reply = exact_runner::Reply::new(move |outcome| {
            if let exact_runner::Outcome::Response(r) = outcome {
                tx.send(serde_json::from_slice::<Json>(&r.body).unwrap())
                    .unwrap();
            }
        });
        p.host().runner().native_slot().handler().unwrap()(body.to_string().into_bytes(), reply);
        p.run_commands(|| ());
        rx.try_recv().unwrap()
    };
    for body in [
        json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"text/plain"}}),
        json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
    ] {
        assert_eq!(
            call(&mut p, body),
            json!({"error":"NotAllowedError", "message":"not in the foreground"})
        );
    }

    // Admitted real probes when WINSTA_ACCESSCLIPBOARD is denied (seq() == None)
    // must reject with NotAllowedError without querying format availability.
    struct ResetOps;
    impl Drop for ResetOps {
        fn drop(&mut self) {
            crate::clipboard::tests::PROBE_OPS.with(|ops| ops.set(None));
        }
    }
    static FORMAT_QUERIES: AtomicUsize = AtomicUsize::new(0);
    fn query_format(mime: &str) -> bool {
        FORMAT_QUERIES.fetch_add(1, Ordering::Relaxed);
        mime == "image/png"
    }
    let _reset = ResetOps;
    FORMAT_QUERIES.store(0, Ordering::Relaxed);
    crate::clipboard::tests::PROBE_OPS.with(|ops| ops.set(Some((|| true, || None, query_format))));
    let denied = json!({"error":"NotAllowedError", "message":"clipboard access was denied"});
    for body in [
        json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"image/png"}}),
        json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"text/plain"}}),
        json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"text/html"}}),
        json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
    ] {
        assert_eq!(call(&mut p, body), denied);
    }
    assert_eq!(FORMAT_QUERIES.load(Ordering::Relaxed), 0);

    // A fresh untouched Windows 11 session legitimately returns seq == 0 with LastError == 0
    // (resolved to Some(0)): both has() and changeCount() must succeed cleanly, and copying
    // afterwards (seq == 0 -> 42) must advance the opaque session-local change token.
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    static SEQ_DENIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    fn read_seq() -> Option<u32> {
        (!SEQ_DENIED.load(Ordering::Relaxed)).then(|| SEQ.load(Ordering::Relaxed))
    }
    SEQ.store(0, Ordering::Relaxed);
    SEQ_DENIED.store(false, Ordering::Relaxed);
    crate::clipboard::tests::PROBE_OPS.with(|ops| ops.set(Some((|| true, read_seq, query_format))));
    assert_eq!(
        call(
            &mut p,
            json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"text/plain"}})
        ),
        json!(false)
    );
    let fresh_token = call(
        &mut p,
        json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
    )
    .as_str()
    .unwrap()
    .to_owned();
    assert!(!fresh_token.is_empty());
    assert_eq!(
        call(
            &mut p,
            json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}})
        ),
        json!(fresh_token)
    );
    assert_eq!(FORMAT_QUERIES.load(Ordering::Relaxed), 1);

    // Once Win32 reports a non-zero sequence number, admitted real probes query formats and return
    // a session-local opaque change token without exposing the raw Win32 sequence number or delta.
    SEQ.store(42, Ordering::Relaxed);
    assert_eq!(
        call(
            &mut p,
            json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"image/png"}})
        ),
        json!(true)
    );
    assert_eq!(
        call(
            &mut p,
            json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"text/plain"}})
        ),
        json!(false)
    );
    assert_eq!(FORMAT_QUERIES.load(Ordering::Relaxed), 3);
    let t0 = call(
        &mut p,
        json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
    )
    .as_str()
    .unwrap()
    .to_owned();
    assert_ne!(t0, fresh_token);
    assert!(!t0.is_empty() && t0 != "42", "must not expose raw Win32 seq: {t0}");
    assert_eq!(
        call(
            &mut p,
            json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}})
        ),
        json!(t0)
    );

    // Jumping by 57 external copies while away advances the session-local token without leaking 99 or 57.
    SEQ.store(99, Ordering::Relaxed);
    let t1 = call(
        &mut p,
        json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
    )
    .as_str()
    .unwrap()
    .to_owned();
    assert_ne!(t0, t1);
    assert_ne!(t1, "99");
    assert_eq!(
        call(
            &mut p,
            json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}})
        ),
        json!(t1)
    );

    // A transient WINSTA_ACCESSCLIPBOARD denial preserves the last observed token once access returns at the same seq.
    SEQ_DENIED.store(true, Ordering::Relaxed);
    assert_eq!(
        call(
            &mut p,
            json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}})
        ),
        denied
    );
    SEQ_DENIED.store(false, Ordering::Relaxed);
    assert_eq!(
        call(
            &mut p,
            json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}})
        ),
        json!(t1)
    );

    // Jumping to 500 or wrapping back through 0 and 42 produces distinct tokens without exposing deltas.
    SEQ.store(500, Ordering::Relaxed);
    let t2 = call(
        &mut p,
        json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
    )
    .as_str()
    .unwrap()
    .to_owned();
    assert_ne!(t1, t2);
    assert_ne!(t2, "500");
    if let (Ok(n0), Ok(n1), Ok(n2)) = (t0.parse::<u64>(), t1.parse::<u64>(), t2.parse::<u64>()) {
        assert_eq!(n1 - n0, n2 - n1, "token step must not leak external copy count delta");
    }
    SEQ.store(0, Ordering::Relaxed);
    let t_wrap = call(
        &mut p,
        json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
    )
    .as_str()
    .unwrap()
    .to_owned();
    assert_ne!(t_wrap, fresh_token);
    assert_ne!(t_wrap, t2);
    SEQ.store(42, Ordering::Relaxed);
    let t3 = call(
        &mut p,
        json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
    )
    .as_str()
    .unwrap()
    .to_owned();
    assert_ne!(t3, t0);
    assert_ne!(t3, t_wrap);

    // Losing foreground focus between the pre-check and the clipboard query must reject
    // both has() and changeCount() without publishing formats or advancing the session token.
    static FOCUS_LIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
    fn focus_live() -> bool {
        FOCUS_LIVE.load(Ordering::Relaxed)
    }
    fn seq_loses_focus() -> Option<u32> {
        FOCUS_LIVE.store(false, Ordering::Relaxed);
        Some(777)
    }
    fn format_loses_focus(mime: &str) -> bool {
        FOCUS_LIVE.store(false, Ordering::Relaxed);
        mime == "image/png"
    }
    FOCUS_LIVE.store(true, Ordering::Relaxed);
    crate::clipboard::tests::PROBE_OPS
        .with(|ops| ops.set(Some((focus_live, seq_loses_focus, query_format))));
    assert_eq!(
        call(
            &mut p,
            json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}})
        ),
        json!({"error":"NotAllowedError", "message":"not in the foreground"})
    );
    FOCUS_LIVE.store(true, Ordering::Relaxed);
    crate::clipboard::tests::PROBE_OPS
        .with(|ops| ops.set(Some((focus_live, read_seq, format_loses_focus))));
    assert_eq!(
        call(
            &mut p,
            json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"image/png"}})
        ),
        json!({"error":"NotAllowedError", "message":"not in the foreground"})
    );
    // Returning to foreground at seq 42 confirms the aborted seq 777 sample did not advance the token.
    crate::clipboard::tests::PROBE_OPS.with(|ops| ops.set(Some((|| true, read_seq, query_format))));
    assert_eq!(
        call(
            &mut p,
            json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}})
        ),
        json!(t3)
    );
    p.end_packages();
}

#[test]
fn probes_issued_during_pending_window_reveal_wait_for_activation_outcome() {
    const CHILD: &str = "EXACT_CLIPBOARD_REVEAL_HOLD_TEST";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "clipboard_package::tests::probes_issued_during_pending_window_reveal_wait_for_activation_outcome",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("EXACT_AGENT", "1")
            .env("EXACT_AGENT_BIND", "clipboard")
            .env("EXACT_PAINTER", "cpu")
            .env("EXACT_GPU_RENDER", "0")
            .env_remove("EXACT_DEVICE")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    use exact_painted::{app::Config, package::Entry};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    struct ResetReveal;
    impl Drop for ResetReveal {
        fn drop(&mut self) {
            crate::clipboard::end_reveal();
            crate::clipboard::tests::PROBE_OPS.with(|ops| ops.set(None));
        }
    }
    static FOREGROUND: AtomicBool = AtomicBool::new(false);
    static FORMAT_QUERIES: AtomicUsize = AtomicUsize::new(0);
    fn is_front() -> bool {
        FOREGROUND.load(Ordering::Relaxed)
    }
    fn query_format(mime: &str) -> bool {
        FORMAT_QUERIES.fetch_add(1, Ordering::Relaxed);
        mime == "image/png"
    }
    let _reset = ResetReveal;
    FOREGROUND.store(false, Ordering::Relaxed);
    FORMAT_QUERIES.store(0, Ordering::Relaxed);
    crate::clipboard::tests::PROBE_OPS
        .with(|ops| ops.set(Some((is_front, || Some(77), query_format))));

    let plan = contract::compile("component App\n  view\n    text \"Clipboard\"\n")
        .unwrap()
        .encode();
    let mut config = Config::from_env(&plan, r#"{"painter":"cpu"}"#);
    config.agent = true;
    config.packages = vec![Entry::of::<Clipboard>("clipboard")];
    let (mut p, err) = exact_painted::app::boot_presenter::<()>(&mut config, (100., 100.)).unwrap();
    assert!(err.is_none(), "{err:?}");
    let send = |p: &mut exact_painted::Presenter<()>, body: Json| -> std::sync::mpsc::Receiver<Json> {
        let (tx, rx) = std::sync::mpsc::channel();
        let reply = exact_runner::Reply::new(move |outcome| {
            if let exact_runner::Outcome::Response(r) = outcome {
                let _ = tx.send(serde_json::from_slice::<Json>(&r.body).unwrap());
            }
        });
        p.host().runner().native_slot().handler().unwrap()(body.to_string().into_bytes(), reply);
        p.run_commands(|| ());
        rx
    };

    // 1. Resident window reopens: PendingShow starts while inactive, probes wait until Focused(true).
    p.set_window_active(false);
    crate::clipboard::begin_reveal();
    let rx_img = send(
        &mut p,
        json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"image/png"}}),
    );
    let rx_cnt = send(
        &mut p,
        json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
    );
    assert!(rx_img.try_recv().is_err());
    assert!(rx_cnt.try_recv().is_err());
    assert_eq!(FORMAT_QUERIES.load(Ordering::Relaxed), 0);

    // Non-app origins are still refused immediately during a pending reveal.
    let rx_tool = send(
        &mut p,
        json!({"extension":"clipboard", "send":"has", "origin":"tool", "args":{"type":"image/png"}}),
    );
    assert_eq!(
        rx_tool.try_recv().unwrap(),
        json!({"error":"NotAllowedError", "message":"person-required"})
    );

    // Spurious settle_reveal() or stale generation while Pending keeps probes held.
    let stale_gen = {
        let g = crate::clipboard::settling_reveal();
        crate::clipboard::begin_reveal();
        g
    };
    crate::clipboard::settle_reveal();
    crate::clipboard::settle_reveal_generation(stale_gen);
    assert!(rx_img.try_recv().is_err());
    assert!(rx_cnt.try_recv().is_err());

    // reveal() transitions to Settling; stale generations and idle turns keep probes held until Focused(true).
    let reveal_gen = crate::clipboard::settling_reveal();
    let rx_txt = send(
        &mut p,
        json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"text/plain"}}),
    );
    crate::clipboard::settle_reveal_generation(stale_gen);
    assert!(rx_img.try_recv().is_err());
    assert!(rx_cnt.try_recv().is_err());
    assert!(rx_txt.try_recv().is_err());

    FOREGROUND.store(true, Ordering::Relaxed);
    p.set_window_active(true);
    crate::clipboard::settle_reveal();
    // The RevealSettled(reveal_gen) event arriving after Focused(true) is a safe no-op.
    crate::clipboard::settle_reveal_generation(reveal_gen);
    assert_eq!(rx_img.try_recv().unwrap(), json!(true));
    let token = rx_cnt.try_recv().unwrap().as_str().unwrap().to_owned();
    assert!(!token.is_empty() && token != "77", "must not expose raw Win32 seq: {token}");
    assert_eq!(rx_txt.try_recv().unwrap(), json!(false));
    assert_eq!(FORMAT_QUERIES.load(Ordering::Relaxed), 2);

    // 2. Denied activation (taskbar flash): stale generation keeps held, matching generation refuses with 0 queries.
    FOREGROUND.store(false, Ordering::Relaxed);
    p.set_window_active(false);
    crate::clipboard::begin_reveal();
    let rx_flash = send(
        &mut p,
        json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"image/png"}}),
    );
    assert!(rx_flash.try_recv().is_err());
    let flash_gen = crate::clipboard::settling_reveal();
    crate::clipboard::settle_reveal_generation(reveal_gen);
    assert!(rx_flash.try_recv().is_err());
    crate::clipboard::settle_reveal_generation(flash_gen);
    assert_eq!(
        rx_flash.try_recv().unwrap(),
        json!({"error":"NotAllowedError", "message":"not in the foreground"})
    );
    assert_eq!(FORMAT_QUERIES.load(Ordering::Relaxed), 2);

    // 3. Cancelled reveal (App::hide() calls end_reveal()): refuses immediately; its old generation cannot settle a newer reveal.
    crate::clipboard::begin_reveal();
    let cancelled_gen = crate::clipboard::settling_reveal();
    let rx_cancel_show = send(
        &mut p,
        json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
    );
    assert!(rx_cancel_show.try_recv().is_err());
    crate::clipboard::end_reveal();
    assert_eq!(
        rx_cancel_show.try_recv().unwrap(),
        json!({"error":"NotAllowedError", "message":"not in the foreground"})
    );
    crate::clipboard::begin_reveal();
    let rx_newer = send(
        &mut p,
        json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"image/png"}}),
    );
    let newer_gen = crate::clipboard::settling_reveal();
    crate::clipboard::settle_reveal_generation(cancelled_gen);
    assert!(rx_newer.try_recv().is_err());
    FOREGROUND.store(true, Ordering::Relaxed);
    p.set_window_active(true);
    crate::clipboard::settle_reveal();
    crate::clipboard::settle_reveal_generation(newer_gen);
    assert_eq!(rx_newer.try_recv().unwrap(), json!(true));
    FOREGROUND.store(false, Ordering::Relaxed);
    p.set_window_active(false);

    // 4. Leaving foreground during pending reveal refuses held probes even if focus later returns.
    crate::clipboard::begin_reveal();
    let rx_bg = send(
        &mut p,
        json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"image/png"}}),
    );
    assert!(rx_bg.try_recv().is_err());
    assert_eq!(
        send(&mut p, json!({"extension":"clipboard", "foreground": false}))
            .try_recv()
            .unwrap(),
        json!({})
    );
    assert_eq!(
        rx_bg.try_recv().unwrap(),
        json!({"error":"NotAllowedError", "message":"not in the foreground"})
    );
    assert_eq!(
        send(&mut p, json!({"extension":"clipboard", "foreground": true}))
            .try_recv()
            .unwrap(),
        json!({})
    );
    crate::clipboard::end_reveal();

    // 5. Request cancellation aborts only the cancelled held probe.
    crate::clipboard::begin_reveal();
    let rx_req10 = send(
        &mut p,
        json!({"extension":"clipboard", "send":"has", "origin":"app", "request":10, "args":{"type":"image/png"}}),
    );
    let rx_req11 = send(
        &mut p,
        json!({"extension":"clipboard", "send":"has", "origin":"app", "request":11, "args":{"type":"image/png"}}),
    );
    assert_eq!(
        send(&mut p, json!({"extension":"clipboard", "cancel": 10}))
            .try_recv()
            .unwrap(),
        json!({})
    );
    assert_eq!(rx_req10.try_recv().unwrap()["error"], "AbortError");
    assert!(rx_req11.try_recv().is_err());
    FOREGROUND.store(true, Ordering::Relaxed);
    p.set_window_active(true);
    let _ = crate::clipboard::settling_reveal();
    crate::clipboard::settle_reveal();
    assert_eq!(rx_req11.try_recv().unwrap(), json!(true));

    // 6. Bounded held-probe queue refuses the 65th probe while settling the first 64.
    FOREGROUND.store(false, Ordering::Relaxed);
    p.set_window_active(false);
    crate::clipboard::begin_reveal();
    let held: Vec<_> = (0..64)
        .map(|_| {
            send(
                &mut p,
                json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
            )
        })
        .collect();
    let rx_65 = send(
        &mut p,
        json!({"extension":"clipboard", "send":"changeCount", "origin":"app", "args":{}}),
    );
    assert_eq!(rx_65.try_recv().unwrap()["error"], "NotReadableError");
    FOREGROUND.store(true, Ordering::Relaxed);
    p.set_window_active(true);
    let _ = crate::clipboard::settling_reveal();
    crate::clipboard::settle_reveal();
    for rx in held {
        assert_eq!(rx.try_recv().unwrap(), json!(token));
    }

    // 7. Package destruction aborts any held probes cleanly.
    FOREGROUND.store(false, Ordering::Relaxed);
    p.set_window_active(false);
    crate::clipboard::begin_reveal();
    let rx_destroy = send(
        &mut p,
        json!({"extension":"clipboard", "send":"has", "origin":"app", "args":{"type":"image/png"}}),
    );
    assert!(rx_destroy.try_recv().is_err());
    p.end_packages();
    assert_eq!(rx_destroy.try_recv().unwrap()["error"], "AbortError");
}

#[test]
fn headless_startup_installs_the_copy_text_adapter() {
    const CHILD: &str = "EXACT_CLIPBOARD_STARTUP_TEST";
    if std::env::var_os(CHILD).is_none() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "clipboard_package::tests::headless_startup_installs_the_copy_text_adapter",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("EXACT_AGENT", "1")
            .env("EXACT_PAINTER", "cpu")
            .env("EXACT_GPU_RENDER", "0")
            .env_remove("EXACT_DEVICE")
            .env_remove("EXACT_AGENT_BIND")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(
            b"{\"op\":\"tree\"}\n{\"op\":\"clock\",\"to\":250}\n{\"op\":\"clock\",\"to\":500}\n{\"op\":\"tree\"}\n{\"op\":\"quit\"}\n"
        ).unwrap();
        let out = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{stdout} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(stdout.contains("\"ready\":true"), "{stdout}");
        assert!(stdout.contains("private-image"), "{stdout}");
        assert!(stdout.contains("replacement"), "{stdout}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!stderr.contains("copyText unsupported"), "{stderr}");
        return;
    }
    #[derive(Default)]
    struct Board;
    impl exact_runner::DataSource for Board {
        fn query(
            &mut self,
            _: &str,
            _: &[exact_runner::Value],
        ) -> Result<exact_runner::Value, exact_runner::DataError> {
            Ok(crate::clipboard::PRIVATE.with(|board| {
                let board = board.borrow();
                exact_runner::Value::record(vec![exact_runner::Value::str(
                    if board.image.is_some() {
                        "private-image"
                    } else {
                        board.text.as_deref().unwrap_or_default()
                    },
                )])
            }))
        }
    }
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255, 0, 0, 128])
        .unwrap();
    exact_windows::clipboard::write(
        Item {
            image: Some(Image::decode(&png).unwrap()),
            text: None,
        },
        true,
    )
    .unwrap();
    let plan = contract::compile(
        r#"shape Board
  text: string
component App
  state tick = 0
  resource copied = board(tick) as shape Board
  action copy
    copyText("replacement")
    tick = tick + 1
  task timer mount
    every(250, copy)
  view
    text copied.text
"#,
    )
    .unwrap()
    .encode();
    let mut config = exact_painted::app::Config::from_env(&plan, "{}");
    assert!(config.agent);
    assert!(!config.windowed());
    assert_eq!(
        crate::clipboard::run_headless::<Board>(&mut config, std::time::Instant::now(), false),
        0
    );
    crate::clipboard::PRIVATE.with(|board| {
        assert!(board.borrow().image.is_none());
        assert!(board.borrow().text.is_none());
    });
}
