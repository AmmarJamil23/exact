use super::*;
use exact_engine_api::FailureKind;

const FIXTURE: &str = include_str!("../tests/route-requests/app.contract");
const MANIFEST: &str = include_str!("../tests/route-requests/app.json");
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

/// Renders with a stub fetcher; returns the answer and every request it was asked.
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

/// The text a reader sees with JavaScript disabled: element content outside tags,
/// `<head>`, `<style>` and `<script>`.
fn visible(html: &str) -> String {
    let mut rest = html.split_once("</head>").map_or(html, |(_, b)| b);
    let mut out = String::new();
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        for skip in ["<script", "<style"] {
            if rest.starts_with(skip) {
                let close = format!("</{}>", &skip[1..]);
                rest = rest.find(&close).map_or("", |i| &rest[i + close.len()..]);
            }
        }
        rest = rest.find('>').map_or("", |i| &rest[i + 1..]);
        out.push(' ');
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn document(answer: Result<Answer, String>) -> (u16, String) {
    match answer {
        Ok(Answer::Document { status, html }) => (status, visible(&html)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn request_route_settles_both_answers_into_visible_html() {
    let (answer, asked) = serve(FIXTURE, "/items/7?q=blue", answers);
    let (status, text) = document(answer);
    assert_eq!(status, 200);
    assert_eq!(text, "7 first-answer second-answer List", "{text}");
    assert_eq!(asked, [format!("GET {ITEM}"), format!("GET {EXTRA}")]);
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
        let (answer, _) = serve(&source, "/items/7?q=blue", |url| match url {
            ITEM => failure.take().unwrap(),
            _ => answers(url),
        });
        let (status, text) = document(answer);
        assert_eq!(status, 200);
        assert_eq!(text, "7 Unavailable second-answer List", "{text}");
    }
    // The unmodified fixture cannot tell a failure from a pending answer.
    let (answer, _) = serve(FIXTURE, "/items/7?q=blue", |url| match url {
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
    let (answer, _) = serve(&source, "/items/7?q=blue", answers);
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
    let (answer, asked) = serve(&source, "/no/such/page", answers);
    let (status, text) = document(answer);
    assert_eq!((status, text.as_str()), (404, "Missing"));
    assert!(asked.is_empty());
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
    let (answer, asked) = serve(&source, "/items/7?q=blue", answers);
    assert_eq!(answer, Ok(Answer::Redirect("/".into())));
    assert!(asked.is_empty());
}

#[test]
fn seeded_work_past_the_route_limit_never_reaches_the_fetcher() {
    let dir = app(FIXTURE);
    let mut asked = 0;
    let answer = render(dir.path(), "/items/7?q=blue", 1, |work| {
        asked += 1;
        answers(&work.url)
    });
    assert!(answer.is_err(), "{answer:?}");
    assert_eq!(asked, 1);
}
#[test]
fn seeded_repeated_request_never_reaches_the_fetcher_twice() {
    // Point `extra` at the item URL so both resources release the same request.
    let source = edit(
        "  url \"https://requests.example/api/extra/{id}?q={query}\"",
        "  url \"https://requests.example/api/item/{id}\"",
    );
    let dir = app(&source);
    let mut asked = Vec::new();
    let answer = render(dir.path(), "/items/7?q=blue", 2, |work| {
        asked.push(work.url.clone());
        answers(&work.url)
    });
    assert!(answer.is_err(), "{answer:?}");
    assert_eq!(asked, [ITEM]);
}

#[test]
fn seeded_map_missing_a_visible_range_refuses_the_render() {
    let dir = app(FIXTURE);
    let (plan, _) = contract::compile_path_mapped(&dir.path().join("app.contract")).unwrap();
    // A map compiled from a one-node app has no range for the fixture's later nodes.
    let other = app("component App:\n  view:\n    text \"Hello\"\n");
    let (_, map) = contract::compile_path_mapped(&other.path().join("app.contract")).unwrap();
    let answer = render_compiled(&plan, &map, dir.path(), "/items/7?q=blue", 2, |work| {
        answers(&work.url)
    });
    assert!(answer.is_err(), "{answer:?}");
}
