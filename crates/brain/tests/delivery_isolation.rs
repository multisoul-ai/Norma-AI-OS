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

#[test]
fn async_saves_do_not_resurrect_cleared_or_superseded_drafts() {
    let dir = tempfile::tempdir().unwrap();
    let store = WorkspaceSessionStore::new(dir.path().into());
    let sid = store.load_or_init_session("a").unwrap().session_id;
    let mut draft = store.load_drafts("a", &sid).unwrap();
    draft.generation = 1;
    draft.parents.insert("parent".into(), "draft".into());
    draft
        .children
        .entry("m".into())
        .or_default()
        .insert("n".into(), "idea".into());
    let old = draft.clone();
    draft.generation += 1;
    draft.parents.clear();
    assert!(store.save_drafts("a", &draft).unwrap());
    assert!(!store.save_drafts("a", &old).unwrap());
    let reload = store.load_drafts("a", &sid).unwrap();
    assert!(reload.parents.is_empty());
    assert_eq!(reload.children["m"]["n"], "idea");
    assert!(store.load_drafts("b", &sid).unwrap().children.is_empty());
    let cleared = store.clear_conversation("a").unwrap();
    draft.generation += 1;
    assert!(!store.save_drafts("a", &draft).unwrap());
    assert!(store
        .load_drafts("a", &cleared.session_id)
        .unwrap()
        .children
        .is_empty());
}

#[test]
fn draft_binding_survives_restart_and_rejects_stale_or_duplicate_choices() {
    let dir = tempfile::tempdir().unwrap();
    let store = WorkspaceSessionStore::new(dir.path().into());
    let (wish, _) = store
        .staff_create_wish_versioned("ws", WishOwner::Agent, "Plan".into(), None, None, None)
        .unwrap();
    let draft: ChartMapPayload=serde_json::from_value(serde_json::json!({
        "destination_summary":"Plan","notes":"","nodes":[
            {"id":"work","title":"Build","category":"execution","actor":"ai","question_or_goal":"Test"},
            {"id":"end","title":"Review","category":"destination","actor":"hitl","blocked_by":["work"]}
        ]
    })).unwrap();
    let create = || {
        store.create_knowledge_map(
            "ws",
            &wish.id,
            draft.clone(),
            &WorkspaceAreaCatalog::default(),
            None,
        )
    };
    let (map, _) = create().unwrap();
    assert!(create().is_err());
    assert!(!map.execution_approved && map.area_id.is_none());
    let bind = |id: &str, project: &str| {
        store.bind_draft_project("ws", &wish.id, id, project.into(), project.into())
    };
    assert!(bind("stale", "a").is_err());
    bind(&map.id, "a").unwrap();
    assert!(bind(&map.id, "b").is_err());
    let restored = WorkspaceSessionStore::new(dir.path().into());
    assert_eq!(
        restored.list_wishes("ws").unwrap()[0].area_id.as_deref(),
        Some("a")
    );
    assert!(
        !restored
            .load_active_map("ws", &map.id)
            .unwrap()
            .execution_approved
    );
    assert_eq!(restored.list_maps("ws").unwrap().len(), 1);
}

#[test]
fn interrupted_queue_recovery_only_removes_the_durable_receipt() {
    use brain::lane::workspace_prompt::QueuedUserInput;
    use norma::protocol::{MessageIntent, TaskMessage};
    let dir = tempfile::tempdir().unwrap();
    let store = WorkspaceSessionStore::new(dir.path().into());
    let sid = store.load_or_init_session("ws").unwrap().session_id;
    let mut draft = store.load_drafts("ws", &sid).unwrap();
    draft.generation = 1;
    for (request_id, wish_id) in [("a", "first"), ("b", "first"), ("c", "other")] {
        draft.pending.push((
            QueuedUserInput {
                request_id: request_id.into(),
                text: "same".into(),
                intent: Some(MessageIntent::AttachWish {
                    wish_id: wish_id.into(),
                }),
                area_id: Some(wish_id.into()),
            },
            Default::default(),
        ));
    }
    assert!(store.save_drafts("ws", &draft).unwrap());
    let q = &draft.pending[0].0;
    store
        .append_request_if_session(
            "ws",
            &sid,
            TaskMessage::User {
                text: q.text.clone(),
            },
            q.intent.clone(),
            q.area_id.clone(),
            Some(&q.request_id),
        )
        .unwrap()
        .unwrap();
    // Process exits without saving a new queue generation.
    let restarted = WorkspaceSessionStore::new(dir.path().into());
    assert_eq!(
        restarted.load_drafts("ws", &sid).unwrap().pending,
        draft.pending[1..]
    );
}

#[test]
fn draft_edits_persist_without_grant_and_reject_cycles_or_stale_saves() {
    use brain::knowledge_map::draft::{apply, Edit};
    let dir = tempfile::tempdir().unwrap();
    let store = WorkspaceSessionStore::new(dir.path().into());
    let (wish, _) = store
        .staff_create_wish_versioned("ws", WishOwner::Agent, "Plan".into(), None, None, None)
        .unwrap();
    let (initial, _) = store
        .create_knowledge_map(
            "ws",
            &wish.id,
            ChartMapPayload {
                destination_summary: "target".into(),
                notes: String::new(),
                area_id: None,
                nodes: vec![MapNodeInput {
                    id: "end".into(),
                    title: "target".into(),
                    question_or_goal: "deliver".into(),
                    actor: NodeActor::Hitl,
                    category: MapNodeCategory::Destination,
                    area_id: None,
                    blocked_by: vec![],
                }],
            },
            &WorkspaceAreaCatalog::default(),
            None,
        )
        .unwrap();
    let save = |id: Option<String>, gate, dependencies| Edit::Save {
        id,
        gate,
        dependencies,
        title: "Evidence".into(),
        goal: "Attach report".into(),
    };
    let update = |map: &norma::protocol::KnowledgeMap, edit| {
        store.change_delivery("ws", map, || true, |m| apply(m, edit))
    };
    let one = update(&initial, save(None, false, vec![])).unwrap();
    let step = one.nodes[1].id.clone();
    assert!(update(&initial, save(None, false, vec![])).is_err());
    let two = update(&one, save(None, true, vec![step.clone()])).unwrap();
    let gate = two.nodes[2].id.clone();
    assert!(update(&two, save(Some(step.clone()), false, vec![gate.clone()])).is_err());
    assert!(update(&two, Edit::Remove(gate.clone())).is_err());
    let reload = WorkspaceSessionStore::new(dir.path().into())
        .load_active_map("ws", &initial.id)
        .unwrap();
    assert_eq!(reload, two);
    assert!(!reload.execution_approved);
    assert!(reload.area_id.is_none() && reload.nodes.iter().all(|n| n.area_id.is_none()));
    assert_eq!(reload.nodes[2].status, NodeStatus::Pending);
    let mut last = update(&reload, Edit::Remove(step)).unwrap();
    assert_eq!(last.nodes[1].id, gate);
    assert_eq!(last.nodes[1].status, NodeStatus::Ready);
    last.execution_approved = true;
    assert!(apply(&mut last, save(None, false, vec![])).is_err());
}

#[test]
fn reading_positions_follow_each_recipient_and_expire_with_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let store = WorkspaceSessionStore::new(dir.path().into());
    let sid = store.load_or_init_session("a").unwrap().session_id;
    let mut draft = store.load_drafts("a", &sid).unwrap();
    draft.generation = 1;
    draft.reading.insert("first".into(), 14);
    draft.reading.insert("second".into(), 29);
    assert!(store.save_drafts("a", &draft).unwrap());
    let reopened = WorkspaceSessionStore::new(dir.path().into());
    assert_eq!(
        reopened.load_drafts("a", &sid).unwrap().reading,
        draft.reading
    );
    assert!(reopened.load_drafts("b", &sid).unwrap().reading.is_empty());
    let new = reopened.clear_conversation("a").unwrap();
    assert!(reopened
        .load_drafts("a", &new.session_id)
        .unwrap()
        .reading
        .is_empty());
}

#[test]
fn worker_questions_survive_restart_without_entering_the_delivery_queue() {
    let dir = tempfile::tempdir().unwrap();
    let store = WorkspaceSessionStore::new(dir.path().into());
    let sid = store.load_or_init_session("a").unwrap().session_id;
    let mut draft = store.load_drafts("a", &sid).unwrap();
    let key = serde_json::json!(["a", "wish", "map", 7, "audit"]).to_string();
    draft
        .worker_replies
        .insert(key.clone(), vec![("What proof?".into(), "Receipt".into())]);
    draft.generation += 1;
    assert!(store.save_drafts("a", &draft).unwrap());
    let restarted = WorkspaceSessionStore::new(dir.path().into());
    let loaded = restarted.load_drafts("a", &sid).unwrap();
    assert_eq!(loaded.worker_replies[&key][0].1, "Receipt");
    assert!(loaded.pending.is_empty());
    assert!(restarted
        .load_drafts("b", &sid)
        .unwrap()
        .worker_replies
        .is_empty());
    let cleared = restarted.clear_conversation("a").unwrap();
    assert!(restarted
        .load_drafts("a", &cleared.session_id)
        .unwrap()
        .worker_replies
        .is_empty());
}

#[test]
fn accepted_child_edit_never_restores_or_consumes_a_later_identical_edit() {
    let dir = tempfile::tempdir().unwrap();
    let store = WorkspaceSessionStore::new(dir.path().into());
    let sid = store.load_or_init_session("ws").unwrap().session_id;
    let (wish, _) = store
        .staff_create_wish_versioned("ws", WishOwner::Agent, "Plan".into(), None, None, None)
        .unwrap();
    let draft: ChartMapPayload=serde_json::from_value(serde_json::json!({
        "destination_summary":"Plan","notes":"","nodes":[
            {"id":"work","title":"Build","category":"execution","actor":"ai","question_or_goal":"Test"},
            {"id":"end","title":"Review","category":"destination","actor":"hitl","blocked_by":["work"]}
        ]
    })).unwrap();
    let (map, _) = store
        .create_knowledge_map(
            "ws",
            &wish.id,
            draft,
            &WorkspaceAreaCatalog::default(),
            None,
        )
        .unwrap();
    let mut book = store.load_drafts("ws", &sid).unwrap();
    book.parents.insert("parent".into(), "keep".into());
    book.edit_child(&map.id, "work", "same".into());
    book.edit_child(&map.id, "other", "keep".into());
    let edit = book.child_id(&map.id, "work").unwrap().to_owned();
    book.generation = 1;
    assert!(store.save_drafts("ws", &book).unwrap());
    let restart = || {
        WorkspaceSessionStore::new(dir.path().into())
            .load_drafts("ws", &sid)
            .unwrap()
    };
    assert!(store
        .submit_requirement("ws", &map, "work", &edit, "same", true)
        .is_err());
    assert_eq!(restart().children[&map.id]["work"], "same");
    let accepted = store
        .submit_requirement("ws", &map, "work", &edit, "same", false)
        .unwrap();
    let recovered = restart();
    assert!(!recovered.children[&map.id].contains_key("work"));
    assert_eq!(recovered.children[&map.id]["other"], "keep");
    assert_eq!(recovered.parents["parent"], "keep");
    let old = book.clone();
    book.edit_child(&map.id, "work", "new".into());
    book.generation += 1;
    assert!(store.save_drafts("ws", &book).unwrap());
    assert_eq!(restart().children[&map.id]["work"], "new");
    book.edit_child(&map.id, "work", "same".into());
    assert_ne!(book.child_id(&map.id, "work"), Some(edit.as_str()));
    book.generation += 1;
    assert!(store.save_drafts("ws", &book).unwrap());
    assert!(!store.save_drafts("ws", &old).unwrap());
    let replay = store
        .submit_requirement("ws", &accepted, "work", &edit, "same", false)
        .unwrap();
    assert_eq!(replay.delivery.changes.len(), 1);
    assert_eq!(restart().children[&map.id]["work"], "same");
}
