//! The store refuses its close: the end says so in `store_close`, `exact close` warns in
//! the store's words and passes, and a run's teardown says it beside the run's output. The
//! writer's close runs; the door answers it with the store's refusal.

use super::*;

/// The store's words for its refusal.
pub(super) const DISK_SAYS: &str = "the disk refused the close's write";

/// The warning both readers begin with.
const REFUSED: &str = "the collection's store refused its close";

/// The notes app in a fresh directory, its session's door answering the writer's close
/// with the store's refusal: the session, the app and its session directory.
fn refusing() -> (Served, PathBuf, PathBuf) {
    let (session, app, dir, _) = copied_from(&app(), WAIT);
    session.gate.arm(|c| c.close_refuses = true);
    (session, app, dir)
}

#[test]
fn a_store_that_refuses_its_close_is_said_by_each_reader() {
    let (session, ..) = refusing();
    match session.client.call(Op::Close) {
        Ok(Answer::Unsaved { ended, .. }) => {
            let why = ended.store_close.clone().unwrap_or_default();
            assert!(why.contains(DISK_SAYS), "{ended:?}");
            assert_eq!(ended.unsaved, 0, "{ended:?}");
        }
        other => panic!("the close says nothing of the store's refusal: {other:?}"),
    }
    let (session, at, _) = refusing();
    let closed = crate::cli::close(&close_request(&at));
    let said = closed.result["store_close"].as_str().unwrap_or_default();
    assert!(said.contains(DISK_SAYS), "{}", closed.result);
    let warned = (closed.findings.iter()).any(|d| d.message.starts_with(REFUSED));
    assert!(warned, "exact close: {:?}", closed.findings);
    let verdict = exact_op::Verdict::of(&closed.findings, false);
    assert_eq!(
        verdict,
        exact_op::Verdict::Pass,
        "nothing the person did is lost"
    );
    let (later, _, dir) = refusing();
    let teardown = crate::after_close(Ok("passed"), crate::close(&dir).map_err(|r| r.message));
    let (value, said) = teardown.expect("the run passes");
    assert_eq!(value, "passed");
    assert!(
        said.iter().any(|s| s.starts_with(REFUSED)),
        "teardown: {said:?}"
    );
    drop((session, later));
}

/// Seed: the end drops the store's refusal of its close, and answers as a clean close.
#[test]
fn seeded_an_end_that_drops_the_close_refusal_fails_the_check() {
    let name =
        "origin_tests::closed::store_close::a_store_that_refuses_its_close_is_said_by_each_reader";
    assert_seed_fails(
        name,
        CLOSE_DROPPED,
        "the close says nothing of the store's refusal: Ok(Closed([]))",
    );
}
