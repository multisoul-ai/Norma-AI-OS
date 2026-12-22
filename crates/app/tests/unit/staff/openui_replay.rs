use super::{
    segments::{split, Part},
    Scope,
};
use brain::session_store::{segments, WorkspaceSessionStore};
use norma::protocol::{ReplyStatus, ReplyTrigger, StaffPart, StaffReply, TaskMessage};

// Append a fragmented reply via the actual session store. Reopening workspace A must not
// rewrite its log, strip Markdown or create a second action. Workspace B must stay empty.
#[test]
fn openui_replay_is_read_only_and_scoped() {
    let temp = tempfile::tempdir().unwrap();
    let store = WorkspaceSessionStore::new(temp.path().into());
    let mut reply = StaffReply::new(1, ReplyTrigger::User);
    reply.push_text("**Before**\n```openui\n");
    reply.push_text(r#"{"kind":"report","title":"Sample","rows":[]}"#);
    reply.push_text("\n```\nAfter");
    reply.parts.push(StaffPart::Proposal(17));
    reply.finish(ReplyStatus::Done, 1);
    let saved = store
        .append_message("A", TaskMessage::Staff(reply), None, None)
        .unwrap();
    let path = segments::segment_path(&store.workspace_dir("A"), 0);
    let before = std::fs::read(&path).unwrap();
    drop(store);
    let reopened = WorkspaceSessionStore::new(temp.path().into());
    let page = segments::read_page(&reopened.workspace_dir("A"), None, 10).unwrap();
    assert_eq!(page, vec![saved], "exactly one persisted reply");
    let TaskMessage::Staff(reply) = &page[0].message else {
        panic!("staff reply missing")
    };
    let [StaffPart::Text(text), StaffPart::Proposal(17)] = &reply.parts[..] else {
        panic!("lost proposal order")
    };
    assert!(
        matches!(
            &split(text, false)[..],
            [Part::Markdown(_), Part::View(_), Part::Markdown(_)]
        ),
        "restore hybrid view"
    );
    assert!(
        segments::read_page(&reopened.workspace_dir("B"), None, 10)
            .unwrap()
            .is_empty(),
        "no crossover"
    );
    assert_eq!(
        std::fs::read(path).unwrap(),
        before,
        "replay must not write"
    );
}

// Navigation away and back increments the epoch even when both identifiers match again.
#[test]
fn openui_stale_panel_is_invalidated() {
    let opened = Scope::resolve(Some("A"), Some("A"), Some(("A", "session")), 2).unwrap();
    assert_ne!(
        Some(opened),
        Scope::resolve(Some("A"), Some("A"), Some(("A", "session")), 3),
        "a previous session is stale"
    );
    assert!(
        Scope::resolve(Some("B"), Some("A"), Some(("A", "session")), 2).is_none(),
        "loading the next workspace"
    );
    assert!(
        Scope::resolve(None, None, None, 0).is_none(),
        "no open workspace"
    );
}

// A workspace may reload metadata while a panel is open. Only the matching persisted
// session can own it, independent of the short-lived ACP connection.
#[test]
fn openui_mismatched_session_is_invalidated() {
    let resolve = |meta| Scope::resolve(Some("A"), Some("A"), meta, 7);
    let opened = resolve(Some(("A", "one"))).expect("loaded session");
    assert_ne!(Some(opened), resolve(Some(("A", "two"))), "session changed");
    for invalid in [None, Some(("B", "one")), Some(("A", ""))] {
        assert!(resolve(invalid).is_none(), "invalid session {invalid:?}");
    }
}
