use super::*;
use exact_engine_api::FailureKind;

const FIXTURE: &str = include_str!("../tests/route-requests/app.contract");
const MANIFEST: &str = include_str!("../tests/route-requests/app.json");
const DETAIL: &str = "/items/7?q=blue";
const ITEM: &str = "https://requests.example/api/item/7";
const EXTRA: &str = "https://requests.example/api/extra/7?q=blue";

fn app(source: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    std::fs::write(dir.path().join("app.json"), MANIFEST).unwrap();
    dir
}

fn edit(from: &str, to: &str) -> String {
    assert_eq!(FIXTURE.matches(from).count(), 1, "{from}");
    FIXTURE.replacen(from, to, 1)
}

fn ok(value: &str) -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![],
        body: format!(r#"{{"value":"{value}"}}"#).into_bytes(),
    }
}

fn serve(
    source: &str,
    url: &str,
    mut reply: impl FnMut(&str) -> Reply,
) -> (Result<Answer, String>, Vec<String>) {
    let dir = app(source);
    let mut asked = Vec::new();
    let answer = render(dir.path(), url, 2, |work| {
        asked.push(format!("{} {}", work.method, work.url));
        reply(&work.url)
    });
    (answer, asked)
}

fn answers(url: &str) -> Reply {
    match url {
        ITEM => ok("first-answer"),
        EXTRA => ok("second-answer"),
        _ => panic!("unexpected request {url}"),
    }
}

// Only the fixture's plain text between body tags counts toward this comparison.
fn body_text(html: &str) -> String {
    html.split_once("<body")
        .unwrap()
        .1
        .split('<')
        .filter_map(|tag| tag.split_once('>'))
        .flat_map(|(_, text)| text.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ")
}

fn document(answer: Result<Answer, String>) -> (u16, String) {
    match answer {
        Ok(Answer::Document { status, html }) => {
            assert!(
                !html.contains("<script"),
                "activation would repeat the GETs"
            );
            (status, body_text(&html))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn request_route_settles_both_answers_into_visible_html() {
    let (answer, asked) = serve(FIXTURE, DETAIL, answers);
    let (status, text) = document(answer);
    assert_eq!(status, 200);
    assert_eq!(text, "7 first-answer second-answer List", "{text}");
    assert_eq!(asked, [format!("GET {ITEM}"), format!("GET {EXTRA}")]);
}

#[test]
fn compiled_route_reuses_its_sources_but_never_a_previous_answer() {
    let dir = app(FIXTURE);
    let path = dir.path().join("app.contract");
    let (plan, map) = contract::compile_path_mapped(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    for value in ["initial", "updated"] {
        let mut asked = Vec::new();
        let answer = render_compiled(&plan, &map, dir.path(), DETAIL, 2, |work| {
            asked.push(work.url.clone());
            ok(value)
        });
        assert_eq!(document(answer).1, format!("7 {value} {value} List"));
        assert_eq!(asked, [ITEM, EXTRA]);
    }
}

#[test]
fn settlement_drains_work_released_by_the_first_reply() {
    let source = edit(
        "extra(id, query) when detail",
        "extra(id, query) when detail && first.value == \"first-answer\"",
    );
    let (answer, asked) = serve(&source, DETAIL, answers);
    assert_eq!(asked, [format!("GET {ITEM}"), format!("GET {EXTRA}")]);
    assert_eq!(document(answer).1, "7 first-answer second-answer List");
}

#[test]
fn web_entry_filters_unrelated_parameters_and_refuses_duplicate_values() {
    let (answer, asked) = serve(FIXTURE, "/items/%37?other=ignore&q=bl%75e", answers);
    assert_eq!(asked, [format!("GET {ITEM}"), format!("GET {EXTRA}")]);
    assert!(matches!(answer, Ok(Answer::Document { status: 200, .. })));
    let (answer, asked) = serve(FIXTURE, "/items/7?q=blue&q=green", answers);
    assert!(asked.is_empty());
    assert!(answer.unwrap_err().contains("Duplicate"));
}

#[test]
fn refused_delivery_stops_before_the_next_fetch() {
    let (answer, asked) = serve(FIXTURE, DETAIL, |_| Reply::Called(Ok(vec![])));
    assert!(answer.unwrap_err().contains("ReplyRefused"));
    assert_eq!(asked, [format!("GET {ITEM}")]);
}

#[test]
fn failed_answer_shows_its_fallback_beside_the_other_answer() {
    let source = edit(
        "text first.value testId=\"first\"",
        "text failed(first) ? \"Unavailable\" : first.value testId=\"first\"",
    );
    let failures = [
        Reply::Failed {
            kind: FailureKind::Network,
            message: "offline".into(),
        },
        Reply::Response {
            status: 503,
            headers: vec![],
            body: vec![],
        },
    ];
    for failure in failures {
        let mut failure = Some(failure);
        let (answer, asked) = serve(&source, DETAIL, |url| match url {
            ITEM => failure.take().unwrap(),
            _ => answers(url),
        });
        let (status, text) = document(answer);
        assert_eq!(asked, [format!("GET {ITEM}"), format!("GET {EXTRA}")]);
        assert_eq!(status, 200);
        assert_eq!(text, "7 Unavailable second-answer List", "{text}");
    }
    // The unmodified fixture cannot tell a failure from a pending answer.
    let (answer, _) = serve(FIXTURE, DETAIL, |url| match url {
        ITEM => Reply::Failed {
            kind: FailureKind::Network,
            message: "offline".into(),
        },
        _ => answers(url),
    });
    assert_eq!(document(answer).1, "7 second-answer List");
}

#[test]
fn authored_head_status_is_the_page_status() {
    let source = edit(
        "        if detail:\n",
        "        if detail:\n          head status=503\n",
    );
    let (answer, _) = serve(&source, DETAIL, answers);
    assert_eq!(document(answer).0, 503);
}

#[test]
fn unknown_url_is_404_and_releases_no_request() {
    let (answer, asked) = serve(FIXTURE, "/no/such/page", answers);
    assert_eq!(
        answer,
        Ok(Answer::Document {
            status: 404,
            html: String::new()
        })
    );
    assert!(asked.is_empty());
    let source = edit(
        "    protected \"/protected\" render=request\n",
        "    protected \"/protected\" render=request\n  notfound render=build\n",
    )
    .replace(
        "        else:\n          text privateAnswer.value",
        "        else:\n          if route.name == \"notfound\":\n            text \"Missing\"\n          text privateAnswer.value",
    );
    let with_status = source.replace(
        "text \"Missing\"",
        "head status=503\n            text \"Missing\"",
    );
    for variant in [&with_status, &source] {
        let (answer, asked) = serve(variant, "/no/such/page", answers);
        assert!(asked.is_empty());
        assert_eq!(document(answer), (404, "Missing".into()));
    }
}

#[test]
fn guard_redirects_before_any_request() {
    let source = edit(
        "    detail \"/items/:id\" render=request\n",
        "    detail \"/items/:id\" render=request:\n      when signedIn else redirect list\n",
    )
    .replace(
        "  state count = 0\n",
        "  state count = 0\n  state signedIn = false\n",
    );
    let (answer, asked) = serve(&source, DETAIL, answers);
    assert_eq!(answer, Ok(Answer::Redirect("/".into())));
    assert!(asked.is_empty());
}

#[test]
fn seeded_work_past_the_route_limit_never_reaches_the_fetcher() {
    let dir = app(FIXTURE);
    let mut asked = 0;
    let answer = render(dir.path(), DETAIL, 1, |work| {
        asked += 1;
        answers(&work.url)
    });
    assert!(answer.is_err(), "{answer:?}");
    assert_eq!(asked, 1);
}

#[test]
fn seeded_third_get_stops_even_when_the_caller_allows_more() {
    let dir = app(&edit("closed(id) when false", "closed(id) when detail"));
    let mut asked = Vec::new();
    let answer = render(dir.path(), DETAIL, 3, |work| {
        asked.push(work.url.clone());
        ok("answer")
    });
    assert_eq!(asked, [ITEM, EXTRA]);
    assert!(answer.unwrap_err().contains("limit"));
}

#[test]
fn seeded_post_never_reaches_the_fetcher() {
    let source = edit(
        "  url \"https://requests.example/api/item/{id}\"",
        "  url \"https://requests.example/api/item/{id}\"\n  method \"POST\"\n  body json",
    );
    let (answer, asked) = serve(&source, DETAIL, |_| ok("answer"));
    assert!(asked.is_empty(), "{asked:?}");
    assert!(answer.unwrap_err().contains("GET"));
}

#[test]
fn seeded_repeated_request_never_reaches_the_fetcher_twice() {
    // Point `extra` at the item URL so both resources release the same request.
    let source = edit(
        "  url \"https://requests.example/api/extra/{id}?q={query}\"",
        "  url \"https://requests.example/api/item/{id}\"",
    );
    let (answer, asked) = serve(&source, DETAIL, answers);
    assert!(answer.unwrap_err().contains("repeats"));
    assert_eq!(asked, [format!("GET {ITEM}")]);
}

#[test]
fn seeded_link_without_a_route_refuses_projection() {
    let source = edit(
        "href=\"/\" testId=\"list-link\"",
        "href=first.value testId=\"list-link\"",
    );
    let (answer, _) = serve(&source, DETAIL, |_| ok("/missing"));
    let error = answer.unwrap_err();
    assert!(error.contains("Unreachable link"), "{error}");
}

#[test]
fn seeded_map_missing_a_visible_range_refuses_the_render() {
    let dir = app(FIXTURE);
    let path = dir.path().join("app.contract");
    let (plan, _) = contract::compile_path_mapped(&path).unwrap();
    // Omit the last visible link from the map, keeping all earlier nodes in place.
    let shorter = edit(
        "          link href=\"/\" testId=\"list-link\":\n            text \"List\"\n",
        "",
    );
    std::fs::write(&path, shorter).unwrap();
    let (_, map) = contract::compile_path_mapped(&path).unwrap();
    let answer = render_compiled(&plan, &map, dir.path(), DETAIL, 2, |work| {
        answers(&work.url)
    });
    let error = answer.unwrap_err();
    assert!(error.contains("no compiler source range"), "{error}");
}
