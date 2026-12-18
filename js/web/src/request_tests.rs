use super::*;

/// A fetch's `redirect`, `cache` and `exactLongPoll` reach the request
/// the page runs (`host/web/src/batch.rs`); a value no host runs is
/// refused, not dropped.
#[test]
fn a_fetch_keeps_its_redirect_cache_and_long_poll() {
    let mut module = Module::new("test", "", "revision");
    module.ready = true;
    module
        .signatures
        .insert("feed".into(), (vec![], Shape::String));
    let mut store = Store::new("", []);
    let key = || call_key(&target_json(Some(Target::Resource(0))), "feed", &[]);
    let turn = |request: &str| format!(r#"{{"tag":1,"call":3,"ticket":1,"request":{request}}}"#);
    let plain = turn(
        r#"{"method":"GET","url":"https://example.test/r","headers":[],"body":"","redirect":"manual","cache":"no-store"}"#,
    );
    let Ok(Answer::Later(request)) = module.step(&mut store, "feed", key(), plain.as_bytes())
    else {
        panic!("a request")
    };
    assert_eq!(request.redirect, exact_runner::Redirect::Manual);
    assert_eq!(request.cache, exact_runner::CacheMode::NoStore);
    let poll = turn(
        r#"{"method":"GET","url":"https://example.test/p","headers":[],"body":"","stream":true,"long_poll":{"cursor":"since","from":"seq","same_cursor_event":true}}"#,
    );
    let Ok(Answer::Later(request)) = module.step(&mut store, "feed", key(), poll.as_bytes()) else {
        panic!("a long poll")
    };
    let terms = request.long_poll.as_deref().expect("its terms");
    assert_eq!(
        (
            terms.cursor.as_str(),
            terms.from.as_str(),
            terms.same_cursor_event
        ),
        ("since", "seq", true)
    );
    let wrong = turn(
        r#"{"method":"GET","url":"https://example.test/r","headers":[],"body":"","redirect":"sideways"}"#,
    );
    assert!(module
        .step(&mut store, "feed", key(), wrong.as_bytes())
        .is_err());
}

/// `exactBodyRange` reaches the request beside its file as `[offset, length]`;
/// a range of any other shape is refused, not dropped.
#[test]
fn a_fetch_keeps_its_body_range() {
    let mut module = Module::new("test", "", "revision");
    module.ready = true;
    module
        .signatures
        .insert("feed".into(), (vec![], Shape::String));
    let mut store = Store::new("", []);
    let key = || call_key(&target_json(Some(Target::Resource(0))), "feed", &[]);
    let turn = |range: &str| {
        format!(
            r#"{{"tag":1,"call":3,"ticket":1,"request":{{"method":"PUT","url":"https://example.test/part","headers":[],"body":"","body_from":"app:/data/a.mp4","body_range":{range}}}}}"#
        )
    };
    let part = turn("[5242880,5242880]");
    let Ok(Answer::Later(request)) = module.step(&mut store, "feed", key(), part.as_bytes()) else {
        panic!("a request")
    };
    assert_eq!(request.body_from.as_deref(), Some("app:/data/a.mp4"));
    assert_eq!(request.body_range, Some((5_242_880, 5_242_880)));
    for wrong in [
        "[9007199254740991,1]",
        "[1]",
        "[-1,2]",
        "[0,1.5]",
        r#"{"offset":0,"length":1}"#,
    ] {
        let refused = module.step(&mut store, "feed", key(), turn(wrong).as_bytes());
        assert!(refused.is_err(), "{wrong}");
    }
}
