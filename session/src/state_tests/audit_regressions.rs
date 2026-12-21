use super::*;
use exact_session_host::selection::{PresentedNode, Query, Selection, Target};

#[test]
fn reopen_refuses_after_second_style_edit_over_external_source_change() {
    let (app, mut state) = hostless_edit_app("reopen-style-external");
    let source = app.0.join("app.contract");
    let before = state.checkpoint();
    assert!(matches!(
        state.handle(edit_opacity("0.8")).unwrap(),
        Answer::StyleSet(Ok(_))
    ));
    let external = std::fs::read_to_string(&source)
        .unwrap()
        .replace("\"A\"", "\"External\"");
    std::fs::write(&source, &external).unwrap();
    assert!(matches!(
        state.handle(edit_opacity("0.7")).unwrap(),
        Answer::StyleSet(Ok(_))
    ));
    let expected = external.replace("0.8", "0.7");
    assert_eq!(std::fs::read_to_string(&source).unwrap(), expected);

    let after = state.checkpoint();
    for checkpoint in [before, after.clone()] {
        let refused = state.handle(Op::Reopen(checkpoint)).unwrap_err();
        assert_eq!(refused.code, Code::NotReproduced, "{refused:?}");
        assert!(refused.message.contains("outside"), "{refused:?}");
        assert_eq!(
            std::fs::read_to_string(&source).unwrap(),
            expected,
            "reopen must not overwrite external edits to app.contract"
        );
        assert_eq!(state.checkpoint(), after);
    }
}

fn board_design(app: &EditApp, state: &mut State<crate::CoreEngine>) -> std::path::PathBuf {
    let design = app.0.join("app.forma");
    let mut text = std::fs::read_to_string(&design).unwrap();
    text.push_str("  note.other = #6b7280  scheme=fixed\n");
    std::fs::write(&design, text).unwrap();
    state.board_config = Some((
        app.0.join(".exact/board"),
        exact_session_host::Hosts::default(),
    ));
    design
}

fn board_edit(value: &str) -> exact_studio::api::Op {
    exact_studio::api::Op::Edit {
        token: "note.ink".into(),
        value: value.into(),
    }
}

#[test]
fn set_token_and_board_edit_refuse_after_external_design_change() {
    let (app, mut state) = hostless_edit_app("token-external");
    let design = board_design(&app, &mut state);
    let before = state.checkpoint();
    let set = |value: &str| {
        Op::Sync(Question::SetToken {
            name: "note.ink".into(),
            value: value.into(),
        })
    };
    assert!(matches!(
        state.handle(set("#222222")).unwrap(),
        Answer::Answered(_)
    ));
    let external = std::fs::read_to_string(&design)
        .unwrap()
        .replace("#6b7280", "#6b7281");
    std::fs::write(&design, &external).unwrap();

    let unchanged = |refused: Refused, code| {
        assert_eq!(refused.code, code, "{refused:?}");
        assert!(refused.message.contains("outside"), "{refused:?}");
        assert_eq!(std::fs::read_to_string(&design).unwrap(), external);
    };
    // Neither edit may overwrite `kept.written` and disarm the guard on reopen.
    unchanged(state.handle(set("#333333")).unwrap_err(), Code::EditRefused);
    let refused = state.studio(board_edit("#444444"), None).unwrap_err();
    unchanged(refused, Code::EditRefused);
    unchanged(
        state.handle(Op::Reopen(before)).unwrap_err(),
        Code::NotReproduced,
    );
}

#[test]
fn board_edit_refreshes_authored_sources_and_guards_repeat_board_edits() {
    let (app, mut state) = hostless_edit_app("board-refresh");
    let design = board_design(&app, &mut state);
    state.authored = Some(crate::authored::Sources::read(&app.0));
    let revision = |state: &State<crate::CoreEngine>| {
        let sources = state.authored.as_ref().unwrap().as_ref().unwrap();
        sources.revision().to_owned()
    };
    let before_rev = revision(&state);
    let edited = state.studio(board_edit("#222222"), None).unwrap();
    assert!(matches!(edited, Answer::Studio(Ok(_))), "{edited:?}");
    let after_rev = revision(&state);
    assert_ne!(
        before_rev, after_rev,
        "BoardOp::Edit must refresh State::authored"
    );

    let external = std::fs::read_to_string(&design)
        .unwrap()
        .replace("#6b7280", "#6b7282");
    std::fs::write(&design, &external).unwrap();
    let refused = state.studio(board_edit("#333333"), None).unwrap_err();
    assert_eq!(refused.code, Code::EditRefused, "{refused:?}");
    assert_eq!(std::fs::read_to_string(&design).unwrap(), external);
}

#[test]
fn holds_presented_does_not_satisfy_unacknowledged_or_refused_revisions() {
    let (_app, mut state) = hostless_edit_app("presented-inflight");
    let Answer::Revision(Ok(Some(rev))) = state.handle(Op::TakeRevision).unwrap() else {
        panic!("expected revision 1");
    };
    let h = rev.header;
    assert_eq!(h.revision, 1);
    assert_eq!(state.seen.engine, 1);
    assert_eq!(state.seen.presented, 0);

    // Unacknowledged in-flight revision must not hold for Until::Presented.
    let miss = state.holds(&Until::Presented(Some(1))).unwrap_err();
    assert!(miss.contains("presented 0"), "{miss}");
    let miss_default = state.holds(&Until::Presented(None)).unwrap_err();
    assert!(miss_default.contains("presented 0"), "{miss_default}");

    // Refusing the revision must not let holds() auto-take and auto-acknowledge the replacement.
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(
        wired_verdict(&mut state, Op::Refuse(ack)),
        Verdict::Accepted
    );
    let miss_after_refuse = state.holds(&Until::Presented(Some(1))).unwrap_err();
    assert!(
        miss_after_refuse.contains("presented 0"),
        "{miss_after_refuse}"
    );
    assert_eq!(state.seen.presented, 0);
    // The client must still be able to take the replacement whole revision itself.
    let Answer::Revision(Ok(Some(replacement))) = state.handle(Op::TakeRevision).unwrap() else {
        panic!("holds() silently stole the replacement revision after Refuse");
    };
    assert_eq!(replacement.header.revision, 2);
}

#[test]
fn holds_presented_updates_seen_presented_selection_staleness_and_replay() {
    let (_app, mut state) = hostless_edit_app("presented-journal");
    let Answer::Selection(Ok(Selection::Mounted(selected))) = state
        .handle(Op::Selection {
            host: None,
            query: Query::Select(Target::TestId("x".into())),
        })
        .unwrap()
    else {
        panic!("expected mounted selection");
    };
    assert_eq!(selected.presented_revision, 0);

    let held = state.holds(&Until::Presented(None)).unwrap();
    assert!(held.contains("presented 1"), "{held}");
    assert_eq!(state.seen.engine, 1);
    assert_eq!(state.seen.presented, 1);

    // Pre-wait PresentedNode must now be rejected as stale.
    let expected = PresentedNode {
        node: selected.node.node.unwrap(),
        site: selected.node.site,
        keys: selected.node.keys.unwrap(),
        presented: selected.presented_revision,
        source_revision: selected.source_revision,
    };
    let Answer::Selected(stale) = state
        .handle(Op::Selected {
            expected,
            property: None,
        })
        .unwrap()
    else {
        panic!("expected selected read");
    };
    assert!(
        stale
            .unwrap_err()
            .contains("the presentation changed while reading the selection"),
        "pre-wait selection must be stale after holds(&Until::Presented)"
    );

    // Reopen and SetStyle must preserve seen.engine and seen.presented via self.between.
    let checkpoint = state.checkpoint();
    assert!(matches!(
        state.handle(Op::Reopen(checkpoint)).unwrap(),
        Answer::Url(_)
    ));
    assert_eq!((state.seen.engine, state.seen.presented), (1, 1));
    assert!(state.holds(&Until::Presented(Some(1))).is_ok());

    assert!(matches!(
        state.handle(edit_opacity("0.8")).unwrap(),
        Answer::StyleSet(Ok(_))
    ));
    assert_eq!((state.seen.engine, state.seen.presented), (1, 1));
    assert!(state.holds(&Until::Presented(Some(1))).is_ok());
}
