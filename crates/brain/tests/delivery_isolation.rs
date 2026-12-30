//! Real file-store regression for two independent children, stale runs and recovery.
use brain::knowledge_map::{NodeStatusUpdate, WorkspaceAreaCatalog};
use brain::session_store::WorkspaceSessionStore;
use norma::protocol::{
    ChartMapPayload, MapNodeCategory, MapNodeInput, NodeActor, NodeStatus, WishOwner,
};

#[test]
fn only_current_receipt_consumes_its_own_requirements() {
    let dir = tempfile::tempdir().unwrap();
    let store = WorkspaceSessionStore::new(dir.path().into());
    let (wish, _) = store
        .staff_create_wish_versioned("ws", WishOwner::Agent, "Delivery".into(), None, None, None)
        .unwrap();
    let nodes = ["a", "b", "end"]
        .into_iter()
        .map(|id| MapNodeInput {
            id: id.into(),
            title: id.into(),
            question_or_goal: "acceptance".into(),
            actor: if id == "end" {
                NodeActor::Hitl
            } else {
                NodeActor::Ai
            },
            category: if id == "end" {
                MapNodeCategory::Destination
            } else {
                MapNodeCategory::Execution
            },
            blocked_by: if id == "end" {
                vec!["a".into(), "b".into()]
            } else {
                vec![]
            },
            area_id: None,
        })
        .collect();
    let (mut map, _) = store
        .create_knowledge_map(
            "ws",
            &wish.id,
            ChartMapPayload {
                destination_summary: "Delivery".into(),
                notes: String::new(),
                area_id: None,
                nodes,
            },
            &WorkspaceAreaCatalog::default(),
            None,
        )
        .unwrap();
    for node in ["a", "b"] {
        map = store
            .submit_requirement("ws", &map, node, node, "extra", false)
            .unwrap();
    }
    let update = |rev| NodeStatusUpdate {
        expected_revision: rev,
        node_id: "a".into(),
        status: NodeStatus::Running,
        summary: None,
        artifact_refs: vec![],
        reason: None,
        now_ms: 12,
        anchor_seq: None,
    };
    assert!(store
        .apply_worker_receipt("ws", &map.id, update(map.revision), "old", || true)
        .is_err());
    map.execution_approved = true;
    map = store.install_worker_config("ws", &map).unwrap();
    assert!(store
        .apply_worker_receipt("ws", &map.id, update(map.revision), "old", || false)
        .is_err());
    let (m, _) = store
        .apply_worker_receipt("ws", &map.id, update(map.revision), "live", || true)
        .unwrap();
    let reload = WorkspaceSessionStore::new(dir.path().into())
        .load_active_map("ws", &map.id)
        .unwrap();
    assert_eq!(m, reload);
    assert_eq!(m.delivery.changes[0].received.as_deref(), Some("live"));
    assert!(m.delivery.changes[1].received.is_none());
    assert!(store
        .apply_worker_receipt("ws", &map.id, update(map.revision), "live", || true)
        .is_err());
}
