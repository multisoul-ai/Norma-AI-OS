#[test]
fn workspace_history_does_not_inherit_preview_map_recipient() {
    let mut ws = WorkspaceStaffState::default();
    ws.wishes
        .push(mk_wish("w", WishOwner::Agent, WishStatus::Open, Some("m")));
    ws.maps
        .insert("m".into(), mk_map("m", "w", NodeStatus::Ready));
    ws.messages
        .push(brain::session_store::segments::SessionMessageRecord {
            seq: 1,
            at_ms: 1,
            intent: None,
            area_id: None,
            message: norma::protocol::TaskMessage::User {
                text: "legacy".into(),
            },
        });
    assert_eq!(ws.focused_map().unwrap().id, "m");
    assert!(ws.chat_wish().is_none());
    ws.show_wish("w".into(), Some("m".into()));
    assert_eq!(ws.chat_wish().unwrap().id, "w");
    ws.show_radar();
    assert!(ws.chat_wish().is_none());
    assert!(ws.messages[0].intent.is_none());
}
