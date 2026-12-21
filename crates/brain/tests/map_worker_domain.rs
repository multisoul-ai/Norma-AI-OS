//! Phase 1 域层 TDD：MapWorker 并发 Running 状态流转、隔离 Token 鉴权、独立运行态/轨迹存储与孤儿节点自愈。

use brain::knowledge_map::{
    create_map, reconcile_orphaned_running_nodes, set_node_status, set_node_status_as_worker,
    NodeStatusUpdate, WorkspaceAreaCatalog,
};
use brain::session_store::WorkspaceSessionStore;
use brain::staff::gate::{authorize_map_worker, map_worker_env, BrainRole, Tokens};
use brain::staff::policy::Verdict;
use norma::protocol::{
    BrainOp, ChartMapPayload, KnowledgeMap, MapNodeCategory, MapNodeInput, MapWorkerAction,
    MapWorkerRun, MapWorkerStatus, MapWorkerTraceEntry, MapWorkerTraceKind, NodeActor, NodeStatus,
    StaffMapOp, StaffWishOp, WishOwner,
};
use std::collections::BTreeSet;

fn sample_parallel_map() -> KnowledgeMap {
    let catalog = WorkspaceAreaCatalog::from_pairs([("a1", "Alpha")]);
    let payload = ChartMapPayload {
        destination_summary: "完成特性并验收".into(),
        notes: String::new(),
        area_id: Some("a1".into()),
        nodes: vec![
            MapNodeInput {
                id: "n1".into(),
                title: "并行调研 A".into(),
                question_or_goal: "调研模块 A".into(),
                category: MapNodeCategory::Research,
                actor: NodeActor::Ai,
                area_id: Some("a1".into()),
                blocked_by: vec![],
            },
            MapNodeInput {
                id: "n2".into(),
                title: "并行调研 B".into(),
                question_or_goal: "调研模块 B".into(),
                category: MapNodeCategory::Execution,
                actor: NodeActor::Ai,
                area_id: Some("a1".into()),
                blocked_by: vec![],
            },
            MapNodeInput {
                id: "n3".into(),
                title: "汇总验证".into(),
                question_or_goal: "合流验证".into(),
                category: MapNodeCategory::Execution,
                actor: NodeActor::Ai,
                area_id: Some("a1".into()),
                blocked_by: vec!["n1".into(), "n2".into()],
            },
            MapNodeInput {
                id: "hitl".into(),
                title: "人工拍板".into(),
                question_or_goal: "确认方向".into(),
                category: MapNodeCategory::Grilling,
                actor: NodeActor::Hitl,
                area_id: Some("a1".into()),
                blocked_by: vec!["n3".into()],
            },
            MapNodeInput {
                id: "dest".into(),
                title: "终点验收".into(),
                question_or_goal: "最终验收".into(),
                category: MapNodeCategory::Destination,
                actor: NodeActor::Hitl,
                area_id: Some("a1".into()),
                blocked_by: vec!["hitl".into()],
            },
        ],
    };
    create_map("map-1", "wish-1", payload, &catalog, 1000, None)
        .expect("测试地图构造成功")
        .0
}

/// 场景：验证 MapWorker 可同时将多个就绪 AI 节点标为 Running 并逐一推进至 Done，但 Staff 仍禁止伪造 Running，且 Worker 严禁越权改 Pending/Hitl/Destination。
/// 数据构造：含两个并行前沿 AI 节点 `n1`、`n2`，下游合流 AI 节点 `n3`，人工节点 `hitl` 与终点 `dest`。
/// 执行过程：分别以 Staff 与 MapWorker 调用状态更新，测试并发 Running → Done 解锁 `n3`，以及非法前置/人工越权拦截。
/// 预期结果：正断言 `n1`/`n2` 可同时处于 Running，两者完成后 `n3` 自动变为 Ready；负断言 Staff 伪造 Running、Worker 抢跑未就绪 `n3` 或改 `hitl` 均被拒绝。
#[test]
fn map_worker_supports_concurrent_running_while_preserving_guards() {
    let mut map = sample_parallel_map();
    let rev = map.revision;
    let staff_err = set_node_status(
        &mut map,
        NodeStatusUpdate {
            expected_revision: rev,
            node_id: "n1".into(),
            status: NodeStatus::Running,
            summary: None,
            artifact_refs: vec![],
            reason: None,
            now_ms: 1001,
            anchor_seq: None,
        },
    )
    .expect_err("幕僚 Staff 仍必须禁止直接伪造 Running");
    assert_eq!(
        staff_err.code, "staff.denied.map_forge_running",
        "Staff 伪造 Running 必须返回原拒绝码"
    );

    let rev = map.revision;
    let premature_err = set_node_status_as_worker(
        &mut map,
        NodeStatusUpdate {
            expected_revision: rev,
            node_id: "n3".into(),
            status: NodeStatus::Running,
            summary: None,
            artifact_refs: vec![],
            reason: None,
            now_ms: 1002,
            anchor_seq: None,
        },
    )
    .expect_err("前置未完成的 Pending 节点不得抢跑进入 Running");
    assert_eq!(
        premature_err.code, "map.node_not_ready",
        "未就绪节点进入 Running 必须返回 map.node_not_ready"
    );

    let rev = map.revision;
    let hitl_err = set_node_status_as_worker(
        &mut map,
        NodeStatusUpdate {
            expected_revision: rev,
            node_id: "hitl".into(),
            status: NodeStatus::Done,
            summary: Some("尝试代答".into()),
            artifact_refs: vec![],
            reason: None,
            now_ms: 1003,
            anchor_seq: None,
        },
    )
    .expect_err("MapWorker 严禁代替用户完成 HITL 节点");
    assert_eq!(
        hitl_err.code, "staff.denied.map_hitl_resolve",
        "越权修改 HITL 节点必须返回 staff.denied.map_hitl_resolve"
    );

    for nid in ["n1", "n2"] {
        let rev = map.revision;
        set_node_status_as_worker(
            &mut map,
            NodeStatusUpdate {
                expected_revision: rev,
                node_id: nid.into(),
                status: NodeStatus::Running,
                summary: None,
                artifact_refs: vec![],
                reason: None,
                now_ms: 1010,
                anchor_seq: None,
            },
        )
        .expect("MapWorker 必须允许同时将多个就绪 AI 节点标为 Running");
    }
    assert_eq!(
        map.nodes
            .iter()
            .filter(|n| n.status == NodeStatus::Running)
            .count(),
        2,
        "并行 subagent 推进时应支持 2 个节点同时处于 Running"
    );

    for nid in ["n1", "n2"] {
        let rev = map.revision;
        set_node_status_as_worker(
            &mut map,
            NodeStatusUpdate {
                expected_revision: rev,
                node_id: nid.into(),
                status: NodeStatus::Done,
                summary: Some(format!("{nid} 完成")),
                artifact_refs: vec![],
                reason: None,
                now_ms: 1020,
                anchor_seq: None,
            },
        )
        .expect("MapWorker 必须能把 Running 节点推进为 Done");
    }
    let n3 = map.nodes.iter().find(|n| n.id == "n3").expect("n3 存在");
    assert_eq!(
        n3.status,
        NodeStatus::Ready,
        "两个并行前置完成后下游 n3 必须自动解锁为 Ready"
    );
}

/// 场景：验证 `BrainRole::MapWorker` Token 严格锁定单张推进图与单次运行，禁止跨图写、改愿望和再派发 Worker。
/// 数据构造：铸造绑定 `(ws-1, map-1, run-1)` 的 MapWorker Token 与环境变量。
/// 执行过程：分别用同图命令、跨图命令、Wish/Worker 操控命令及过期 run_id 校验授权。
/// 预期结果：正断言同图读写与 `projects`/`report` 放行，环境变量注入 `NORMA_BRAIN_TOKEN` 与 `NORMA_WORKSPACE_ID`；负断言跨图、改愿望、调 `map worker` 及非活跃 run 均被拒。
#[test]
fn map_worker_token_isolates_single_map_and_blocks_escalation() {
    let tokens = Tokens::new("main-secret");
    let tok = tokens.mint_for_map_worker("ws-1", "map-1", "run-1");
    assert_eq!(
        tokens.role(&tok),
        Some(BrainRole::MapWorker),
        "MapWorker token 必须识别为 BrainRole::MapWorker"
    );
    let binding = tokens
        .map_worker_binding(&tok)
        .expect("应能读取 MapWorkerBinding");

    let same_map_op = BrainOp::Map {
        op: StaffMapOp::SetNodeStatus {
            map_id: "map-1".into(),
            expected_revision: 1,
            node_id: "n1".into(),
            status: NodeStatus::Running,
            summary: None,
            artifact_refs: vec![],
            reason: None,
        },
    };
    assert_eq!(
        authorize_map_worker(&same_map_op, &binding, Some("run-1")),
        Verdict::Allow,
        "活跃 run 操作本 map_id 必须放行"
    );
    assert_eq!(
        authorize_map_worker(&same_map_op, &binding, Some("run-other")),
        Verdict::Denied {
            code: "staff.denied.inactive_turn"
        },
        "非活跃 run_id 必须被拒绝"
    );

    let other_map_op = BrainOp::Map {
        op: StaffMapOp::Get { id: "map-2".into() },
    };
    assert_eq!(
        authorize_map_worker(&other_map_op, &binding, Some("run-1")),
        Verdict::Denied {
            code: "staff.denied.other_map"
        },
        "跨推进图读写必须返回 staff.denied.other_map"
    );

    let wish_op = BrainOp::Wish {
        op: StaffWishOp::List,
    };
    assert_eq!(
        authorize_map_worker(&wish_op, &binding, Some("run-1")),
        Verdict::Denied {
            code: "staff.denied.map_worker_scope"
        },
        "MapWorker 严禁直接操作愿望清单"
    );

    let nested_worker_op = BrainOp::Map {
        op: StaffMapOp::Worker {
            action: MapWorkerAction::Cancel {
                map_id: "map-1".into(),
            },
        },
    };
    assert_eq!(
        authorize_map_worker(&nested_worker_op, &binding, Some("run-1")),
        Verdict::Denied {
            code: "staff.denied.map_worker_scope"
        },
        "MapWorker 严禁调用 Super 的 map worker 控制命令"
    );

    let env = map_worker_env(&[("NORMA_BRAIN_TOKEN".into(), "old".into())], &tok, "ws-1");
    assert!(
        env.iter()
            .any(|(k, v)| k == "NORMA_BRAIN_TOKEN" && v == &tok),
        "环境变量必须替换为专属 MapWorker token"
    );
    assert!(
        env.iter()
            .any(|(k, v)| k == "NORMA_WORKSPACE_ID" && v == "ws-1"),
        "环境变量必须注入 NORMA_WORKSPACE_ID 支持后台路由"
    );

    tokens.revoke_map_worker(&tok);
    assert_eq!(tokens.role(&tok), None, "revoke 后 token 必须立即失效");
}

/// 场景：独立运行态 `.worker.json` 与轨迹 `.trace.jsonl` 不污染 `KnowledgeMap.revision`，且启动自愈可把孤儿 Running 节点恢复为 Ready 解除愿望删除锁。
/// 数据构造：临时目录中的 `WorkspaceSessionStore`，创建愿望与推进图，将 `n1` 标为 Running，同时写入 `.worker.json` 与 `.trace.jsonl`。
/// 执行过程：核对 `.worker.json` 写入前后地图 revision 不变、不混入 `list_maps()`；然后模拟无活跃进程启动调用 `reconcile_orphaned_running_maps`。
/// 预期结果：正断言轨迹读写完整、重启后 `n1` 恢复为 Ready 且不再阻止删除愿望、`.worker.json` 标记为中断失败；负断言 `list_maps()` 绝不把 `.worker.json` 当地图解析。
#[test]
fn worker_store_isolation_and_orphan_running_recovery() {
    let dir = tempfile::tempdir().expect("创建临时状态目录");
    let store = WorkspaceSessionStore::new(dir.path().to_path_buf());
    let catalog = WorkspaceAreaCatalog::from_pairs([("a1", "Alpha")]);
    let (wish, _) = store
        .staff_create_wish_versioned(
            "ws-1",
            WishOwner::Agent,
            "实现特性".into(),
            Some("a1".into()),
            Some("Alpha".into()),
            None,
        )
        .expect("创建愿望");
    let base_map = sample_parallel_map();
    let payload = ChartMapPayload {
        destination_summary: base_map.destination_summary,
        notes: base_map.notes,
        area_id: base_map.area_id,
        nodes: base_map
            .nodes
            .into_iter()
            .map(|n| MapNodeInput {
                id: n.id,
                title: n.title,
                question_or_goal: n.question_or_goal,
                category: n.category,
                actor: n.actor,
                area_id: n.area_id,
                blocked_by: n.blocked_by,
            })
            .collect(),
    };
    let (map, _) = store
        .create_knowledge_map("ws-1", &wish.id, payload, &catalog, None)
        .expect("创建推进图");
    let (running_map, _) = store
        .worker_set_node_status(
            "ws-1",
            &map.id,
            NodeStatusUpdate {
                expected_revision: map.revision,
                node_id: "n1".into(),
                status: NodeStatus::Running,
                summary: None,
                artifact_refs: vec![],
                reason: None,
                now_ms: 2000,
                anchor_seq: None,
            },
        )
        .expect("标为 Running");
    let rev_before = running_map.revision;

    let run = MapWorkerRun {
        run_id: "run-9".into(),
        map_id: map.id.clone(),
        status: MapWorkerStatus::Running,
        backend: "claude".into(),
        model: Some("opus".into()),
        effort: None,
        active_focus_node_id: Some("n1".into()),
        started_at_ms: 2000,
        last_activity_ms: 2005,
        last_summary: None,
        last_error: None,
        pause_reason: None,
        no_progress_continues: 0,
        queued_messages: 0,
    };
    store.save_worker_run("ws-1", &run).expect("保存运行态");
    store
        .append_worker_trace(
            "ws-1",
            &map.id,
            &MapWorkerTraceEntry {
                seq: 1,
                at_ms: 2006,
                kind: MapWorkerTraceKind::Tool,
                title: "Read".into(),
                detail: "crates/brain/src/lib.rs".into(),
                status: Some("completed".into()),
            },
        )
        .expect("追加轨迹");

    let listed = store.list_maps("ws-1").expect("列出推进图");
    assert_eq!(
        listed.len(),
        1,
        "list_maps 不得把 .worker.json 误解析为地图"
    );
    assert_eq!(
        listed[0].revision, rev_before,
        "写 .worker.json 与 .trace.jsonl 绝不得递增 KnowledgeMap.revision"
    );
    let traces = store
        .read_worker_traces("ws-1", &map.id, 10)
        .expect("读取轨迹");
    assert_eq!(traces.len(), 1, "应读回刚写入的 1 条轨迹");
    assert_eq!(traces[0].title, "Read", "轨迹标题必须一致");

    let (reconciled_maps, reconciled_runs) = store
        .reconcile_orphaned_running_maps("ws-1", &BTreeSet::new())
        .expect("启动自愈成功");
    let recovered_n1 = reconciled_maps[0]
        .nodes
        .iter()
        .find(|n| n.id == "n1")
        .expect("n1 存在");
    assert_eq!(
        recovered_n1.status,
        NodeStatus::Ready,
        "无活跃进程时孤儿 Running 节点必须自愈为 Ready"
    );
    assert!(
        !recovered_n1.protects_wish_from_deletion(),
        "自愈后节点不得继续锁死愿望删除"
    );
    assert_eq!(
        reconciled_runs[0].status,
        MapWorkerStatus::Failed,
        "无活跃进程时残留 Running 的 .worker.json 必须收口为 Failed"
    );

    // 直接验证纯函数不触碰非 Running 节点
    let mut pure_map = sample_parallel_map();
    assert!(
        reconcile_orphaned_running_nodes(&mut pure_map, 3000).is_empty(),
        "无 Running 节点时自愈函数不得无故改动 revision"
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

/// 模拟用户收窄授权后迟到的旧启动请求。覆盖旧配置会让已经撤销的提交权限复活。
#[test]
fn late_relaunch_cannot_replace_a_newer_grant() {
    let dir = tempfile::tempdir().unwrap();
    let store = WorkspaceSessionStore::new(dir.path().to_path_buf());
    let mut map = sample_parallel_map();
    map.execution_approved = true;
    map.worker_config = Some(norma::protocol::MapWorkerConfig {
        grant: Some(norma::protocol::MapWorkerGrant {
            confirmed_goal: "只查原因".into(),
            repository: None,
            project_roots: vec![],
            confirmed_at_ms: 20,
        }),
        ..Default::default()
    });
    store.save_map("ws", &map).unwrap();
    let grant = map.worker_config.as_mut().unwrap().grant.as_mut().unwrap();
    grant.confirmed_at_ms = 10;
    grant.confirmed_goal = "修复并提 PR".into();
    assert!(
        store.install_worker_config("ws", &map).is_err(),
        "更早的授权不能覆盖新授权"
    );
    map.worker_config = None;
    assert!(
        store.install_worker_config("ws", &map).is_err(),
        "旧版无授权请求不可抹除只读限制"
    );
}

/// 所有前置已经完成，用户验收最后一个节点。重新从磁盘读取时，不能再次显示待验收。
#[test]
fn final_acceptance_closes_the_saved_run() {
    let dir = tempfile::tempdir().unwrap();
    let store = WorkspaceSessionStore::new(dir.path().to_path_buf());
    let mut map = sample_parallel_map();
    map.execution_approved = true;
    for n in &mut map.nodes {
        n.status = if n.id == map.destination_id {
            NodeStatus::Ready
        } else {
            NodeStatus::Done
        };
    }
    store.save_map("ws", &map).unwrap();
    let run: MapWorkerRun = serde_json::from_value(serde_json::json!({
        "map_id":map.id,"run_id":"run1","backend":"codex","status":"paused_hitl",
        "started_at_ms":1,"last_activity_ms":2,"queued_messages":0,"pause_reason":"review"
    }))
    .unwrap();
    store.save_worker_run("ws", &run).unwrap();
    store
        .user_complete_map_node("ws", &map.id, &map.destination_id, Some("验收通过".into()))
        .unwrap();
    let after = store.load_worker_run("ws", &map.id).unwrap().unwrap();
    assert_eq!(after.status, MapWorkerStatus::Completed, "验收完成必须落盘");
    assert_eq!(after.pause_reason, None, "不保留待验收原因");
}
