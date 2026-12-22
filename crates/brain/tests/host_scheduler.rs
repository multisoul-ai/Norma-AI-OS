//! 串行图的回合、证据与用户主权回归。全部使用临时目录和合成事件。
use brain::knowledge_map::{
    create_map, hosted as h, user_complete_node, user_exclude_node, user_restore_node,
    WorkspaceAreaCatalog,
};
use brain::lane::host_delivery as delivery;
use brain::session_store::WorkspaceSessionStore;
use norma::protocol::{
    ChartMapPayload, HostCheck, HostControl as Control, HostStage as Stage, KnowledgeMap,
    MapNodeCategory, MapNodeInput, MapWorkerConfig, MapWorkerGrant, NodeActor,
    NodeStatus as Status, WishOwner, WishStatus,
};
use serde_json::json;
fn payload(len: usize) -> ChartMapPayload {
    let nodes = (0..=len)
        .map(|i| MapNodeInput {
            id: format!("n{i}"),
            title: format!("步骤 {i}"),
            question_or_goal: "检查".into(),
            category: if i == len {
                MapNodeCategory::Destination
            } else {
                MapNodeCategory::Execution
            },
            actor: if i == len {
                NodeActor::Hitl
            } else {
                NodeActor::Ai
            },
            area_id: Some("a1".into()),
            blocked_by: if i == 0 {
                vec![]
            } else {
                vec![format!("n{}", i - 1)]
            },
        })
        .collect();
    ChartMapPayload {
        destination_summary: "交付".into(),
        notes: String::new(),
        area_id: Some("a1".into()),
        nodes,
    }
}
fn authorize(map: &mut KnowledgeMap) {
    map.execution_approved = true;
    map.worker_config = Some(MapWorkerConfig {
        backend: "claude".into(),
        grant: Some(MapWorkerGrant {
            confirmed_goal: map.destination_summary.clone(),
            project_roots: vec!["/tmp".into()],
            repository: None,
            confirmed_at_ms: 1,
        }),
        ..Default::default()
    });
}
fn fixture(len: usize) -> KnowledgeMap {
    let catalog = WorkspaceAreaCatalog::from_pairs([("a1", "Alpha")]);
    let (mut map, _) = create_map("map-demo", "w-demo", payload(len), &catalog, 1, None).unwrap();
    h::enroll(&mut map);
    map
}
fn ready(len: usize) -> KnowledgeMap {
    let mut m = fixture(len);
    authorize(&mut m);
    m.host_schedule.as_mut().unwrap().control = Control::Enabled;
    m
}
fn start(map: &mut KnowledgeMap) {
    h::dispatch(map, "run", false, "absent", 1).unwrap();
    h::started(map).unwrap();
}
fn pass(map: &mut KnowledgeMap) {
    h::submit(
        map,
        "submitted",
        "result",
        "已核实",
        vec!["tool".into()],
        "verified".into(),
    )
    .unwrap();
    h::begin_review(map).unwrap();
    h::decide(map, "pass", "approved", 10).unwrap();
}

/// 构造单项、分支、未授权和未知版本图。只有获批且可识别的串行图能派发。
#[test]
fn enrollment_requires_complete_chain_and_valid_grant() {
    assert!(fixture(1).host_schedule.is_none());
    let mut map = fixture(3);
    assert!(h::dispatch(&mut map, "run", true, "", 1).is_err());
    map.nodes[2].blocked_by = vec!["n0".into()];
    assert!(h::chain(&map).is_none());
    let mut m = ready(2);
    m.host_schedule.as_mut().unwrap().version = 2;
    assert!(h::dispatch(&mut m, "run", true, "", 1).is_err());
}

/// 首项两轮后提交复核，检查旧回执去重、冲突、暂停与恢复，验收返工只重置指定后缀。
#[test]
fn turn_review_pause_and_rework_are_separate() {
    let mut m = ready(2);
    start(&mut m);
    let first = h::validate(&m).unwrap().attempt.clone().unwrap();
    h::submit(&mut m, "continue", "next", "进度", vec![], "absent".into()).unwrap();
    let next = h::validate(&m).unwrap().attempt.clone().unwrap();
    assert_eq!(first.id, next.id);
    assert_ne!(first.turn_id, next.turn_id);
    assert!(
        h::duplicate(&m, "turn", "n0", &first.id, &first.turn_id, "next")
            .unwrap()
            .is_some()
    );
    assert_eq!(
        h::duplicate(&m, "turn", "n0", &first.id, &first.turn_id, "changed")
            .unwrap_err()
            .code,
        "map.result_conflict"
    );
    assert!(user_complete_node(&mut m, "n2", None, 5).is_err());
    h::started(&mut m).unwrap();
    pass(&mut m);
    assert_eq!(
        (m.nodes[0].status, m.nodes[1].status),
        (Status::Done, Status::Ready)
    );
    h::interrupt(&mut m, "pause", Control::Paused);
    assert!(h::dispatch(&mut m, "run", false, "", 1).is_err());
    h::dispatch(&mut m, "run", true, "", 1).unwrap();
    assert!(h::dispatch(&mut m, "run", true, "", 1).is_err());
    pass(&mut m);
    assert_eq!(
        h::validate(&m).unwrap().control,
        Control::AwaitingAcceptance
    );
    h::rework(&mut m, "n1").unwrap();
    assert_eq!(m.nodes[0].status, Status::Done);
    assert!(m.nodes[1].artifact_refs.is_empty());
    start(&mut m);
    pass(&mut m);
    user_complete_node(&mut m, "n2", None, 30).unwrap();
    assert_eq!(h::validate(&m).unwrap().control, Control::Accepted);
}

/// 连续排除不能绕过首个未完成前置。排除全部不能送验。受阻关闭后可恢复更早的前置。
#[test]
fn exclusions_preserve_dependencies_and_blocked_frontier() {
    let mut m = ready(4);
    for id in ["n1", "n2"] {
        user_exclude_node(&mut m, id, None, 2).unwrap();
    }
    assert_eq!(m.nodes[3].blocked_by, ["n2"]);
    assert_eq!(m.nodes[3].status, Status::Pending);
    for id in ["n0", "n3"] {
        user_exclude_node(&mut m, id, None, 3).unwrap();
    }
    assert_eq!(m.nodes[4].status, Status::Pending);
    assert!(user_complete_node(&mut m, "n4", None, 4).is_err());
    user_restore_node(&mut m, "n1", 5).unwrap();
    start(&mut m);
    h::submit(
        &mut m,
        "blocked",
        "blocked",
        "阻塞",
        vec![],
        "absent".into(),
    )
    .unwrap();
    assert!(h::validate(&m).unwrap().attempt.is_none());
    h::interrupt(&mut m, "pause", Control::Paused);
    user_restore_node(&mut m, "n0", 6).unwrap();
    assert_eq!(h::frontier(&m), Some(0));
    h::dispatch(&mut m, "run2", true, "absent", 7).unwrap();
    pass(&mut m);
    assert_eq!(m.nodes[1].status, Status::Failed);
    assert!(h::dispatch(&mut m, "run2", false, "absent", 8).is_err());
}

/// 三次 continue 后中止，序列化重启不清零。无证据与旧复核号不能通过。
#[test]
fn no_progress_survives_restart_and_stale_review_is_invalid() {
    let mut m = ready(2);
    start(&mut m);
    for _ in 0..3 {
        h::submit(
            &mut m,
            "continue",
            "body",
            "无进展",
            vec![],
            "absent".into(),
        )
        .unwrap();
        m = serde_json::from_value(json!(m)).unwrap();
    }
    assert_eq!(m.nodes[0].status, Status::Failed);
    assert_eq!(
        h::validate(&m).unwrap().attempt.as_ref().unwrap().stage,
        Stage::Interrupted
    );
    h::dispatch(&mut m, "next", true, "absent", 2).unwrap();
    h::submit(&mut m, "submitted", "body", "声明", vec![], "absent".into()).unwrap();
    h::begin_review(&mut m).unwrap();
    let a = h::validate(&m).unwrap().attempt.clone().unwrap();
    let fake = json!({"attempt_id":a.id,"review_id":a.review_id,"decision":"pass","reason":"ok","evidence":[]});
    assert!(delivery::review(&fake.to_string(), &a).is_none());
    h::decide(&mut m, "pass", "fake", 4).unwrap();
    h::begin_review(&mut m).unwrap();
    assert_ne!(
        h::validate(&m).unwrap().attempt.as_ref().unwrap().review_id,
        a.review_id
    );
    assert_ne!(m.nodes[0].status, Status::Done);
}

/// 模拟原生工具启动与退出，退出码、产物、成功行缺一不可，拒绝软链。
#[test]
fn artifact_and_exit_status_are_bound_to_one_tool() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("a");
    let check = HostCheck {
        artifact: "a".into(),
        command: "test".into(),
        success: "ok".into(),
    };
    for (exit, output, changed) in [
        (1, "ok", false),
        (0, "not ok", false),
        (0, "ok", true),
        (0, "ok", false),
    ] {
        std::fs::write(&path, "fresh").unwrap();
        let mut checks = delivery::Checks::default();
        checks.observe(&json!({"toolCallId":"id","sessionUpdate":"tool_call","kind":"execute","rawInput":{"cwd":root,"command":"test"}}),root,&check);
        if changed {
            std::fs::write(&path, "changed").unwrap();
        }
        checks.observe(&json!({"toolCallId":"id","sessionUpdate":"tool_call_update","status":"completed","rawOutput":{"exit_code":exit},"content":[{"text":output}]}),root,&check);
        assert_eq!(
            checks.verified.is_some(),
            exit == 0 && output == "ok" && !changed
        );
    }
    #[cfg(unix)]
    {
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/dev/null", &path).unwrap();
        assert!(delivery::artifact(root, &check).is_none());
    }
}

/// 在独立测试进程的隔离根内建图并批准。旧配置、旧整图、取消后的提交均不可覆盖。
#[test]
fn store_rejects_stale_writes_and_cancels_before_wish_completion() {
    let dir = tempfile::tempdir().unwrap();
    std::env::set_var("NORMA_TEST_DATA_ROOT", dir.path());
    std::env::set_var("NORMA_HOST_SCHEDULER_V1", "1");
    let store = WorkspaceSessionStore::new(dir.path().to_owned());
    let catalog = WorkspaceAreaCatalog::from_pairs([("a1", "Alpha")]);
    let (wish, _) = store
        .staff_create_wish_versioned("ws", WishOwner::Agent, "交付".into(), None, None, None)
        .unwrap();
    let (mut m, _) = store
        .create_knowledge_map("ws", &wish.id, payload(2), &catalog, None)
        .unwrap();
    authorize(&mut m);
    let approved = store.install_worker_config("ws", &m).unwrap();
    let mut stale = approved.clone();
    stale.worker_config.as_mut().unwrap().backend = "other".into();
    assert!(store
        .host_transition("ws", &stale, || true, h::started)
        .is_err());
    stale.host_schedule = None;
    assert!(store.save_map("ws", &stale).is_err());
    assert!(store
        .host_transition(
            "ws",
            &approved,
            || false,
            |m| h::dispatch(m, "run", false, "", 1)
        )
        .is_err());
    let running = store
        .host_transition(
            "ws",
            &approved,
            || true,
            |m| h::dispatch(m, "run", false, "", 1),
        )
        .unwrap();
    store
        .set_wish_and_workers("ws", &wish.id, WishStatus::Done, true)
        .unwrap();
    assert!(store
        .host_transition("ws", &running, || true, h::started)
        .is_err());
    store
        .user_set_wish_status("ws", &wish.id, WishStatus::Open)
        .unwrap();
    assert_eq!(
        h::validate(&store.load_active_map("ws", &m.id).unwrap())
            .unwrap()
            .control,
        Control::Cancelled
    );
}

/// 模拟 PR 创建已发出但回包前退出。重建存储后阻止同图再次创建，另一图仍有独立机会。
#[test]
fn worker_effect_claim_survives_restart_and_is_scoped() {
    let dir = tempfile::tempdir().expect("store");
    let store = || WorkspaceSessionStore::new(dir.path().to_owned());
    let claim = |map: &str| {
        store()
            .claim_worker_effect("ws-1", map, "pr:branch")
            .expect("claim")
    };
    assert!(claim("map-a"), "首次可发起");
    assert!(!claim("map-a"), "恢复时必须先核实结果，不能重复创建");
    assert!(claim("map-b"), "其他图独立");
}
