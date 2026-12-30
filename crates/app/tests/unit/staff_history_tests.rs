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

#[test]
fn owner_and_status_filter_intersect_without_retargeting_the_composer() {
    let mut ws = WorkspaceStaffState::default();
    ws.wishes
        .push(mk_wish("a", WishOwner::Agent, WishStatus::Open, Some("m")));
    ws.wishes
        .push(mk_wish("b", WishOwner::Me, WishStatus::Open, None));
    ws.wishes
        .push(mk_wish("c", WishOwner::Agent, WishStatus::Open, None));
    let mut map = mk_map("m", "a", NodeStatus::Ready);
    map.execution_approved = false;
    ws.maps.insert("m".into(), map);
    ws.show_wish("b".into(), None);
    ws.wish_filter = WishFilter::Agent;
    assert_eq!(ws.filtered_wishes().len(), 2);
    ws.status_filter = Some(0);
    assert_eq!(
        ws.filtered_wishes()
            .iter()
            .map(|w| w.id.as_str())
            .collect::<Vec<_>>(),
        ["a"]
    );
    ws.wish_filter = WishFilter::Me;
    assert!(ws.filtered_wishes().is_empty());
    assert_eq!(ws.chat_wish().unwrap().id, "b");
    let restored = ws.wishes[2].clone();
    ws.reconcile_after_wish_restored(&restored);
    assert_eq!(ws.status_filter, None);
    assert_eq!(ws.wish_filter, WishFilter::All);
    assert_eq!(ws.chat_wish().unwrap().id, "c");
}
