use brain::knowledge_map::{
    apply_patch, bind_worker, clear_worker_question, compute_metrics, create_map, expand_fog,
    mark_worker_failed, mark_worker_finished_pending_review, set_node_status, set_worker_question,
    user_complete_node, user_exclude_node, user_restore_node, validate_dispatchable,
    NodeStatusUpdate, WorkspaceAreaCatalog,
};
use norma::protocol::{
    ChartMapPayload, ExpandFogPayload, MapNodeCategory, MapNodeInput, MapPatchOp, NodeActor,
    NodeStatus, NodeWorkerState,
};

fn catalog() -> WorkspaceAreaCatalog {
    WorkspaceAreaCatalog::from_pairs([
        ("area-os", "Norma-AI-OS"),
        ("area-web", "norma-web"),
        ("area-dormant", "norma-docs"),
    ])
}

fn node(
    id: &str,
    title: &str,
    category: MapNodeCategory,
    actor: NodeActor,
    area_id: Option<&str>,
    blocked_by: &[&str],
) -> MapNodeInput {
    MapNodeInput {
        id: id.into(),
        title: title.into(),
        question_or_goal: format!("goal for {title}"),
        category,
        actor,
        area_id: area_id.map(str::to_owned),
        blocked_by: blocked_by.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn sample_payload() -> ChartMapPayload {
    ChartMapPayload {
        destination_summary: "完成跨项目计费上线".into(),
        notes: "后端改 area-os，前端改 area-web".into(),
        area_id: None,
        nodes: vec![
            node(
                "n_res",
                "调研接口协议",
                MapNodeCategory::Research,
                NodeActor::Ai,
                Some("area-os"),
                &[],
            ),
            node(
                "n_me",
                "法务确认条款",
                MapNodeCategory::Execution,
                NodeActor::Me,
                None,
                &[],
            ),
            node(
                "n_hitl",
                "拍板计费方案",
                MapNodeCategory::Grilling,
                NodeActor::Hitl,
                Some("area-web"),
                &["n_res"],
            ),
            node(
                "n_fog",
                "对账边界迷雾",
                MapNodeCategory::Fog,
                NodeActor::Ai,
                Some("area-dormant"),
                &["n_hitl"],
            ),
            node(
                "dest",
                "计费正式上线",
                MapNodeCategory::Destination,
                NodeActor::Hitl,
                None,
                &["n_me", "n_fog"],
            ),
        ],
    }
}

/// 场景：创建跨项目知识地图（包含休眠项目 area-dormant）并自动计算拓扑分层与剩余步数。
/// 数据构造：5 节点 DAG（n_res -> n_hitl -> n_fog -> dest；n_me -> dest）。
/// 执行过程：调用 `create_map`，同时构造跨工作空间非法 area_id 与成环用例验证拦截。
/// 预期结果：合法图 revision=1、remaining=4、fog=1、自动分层 4 层；非法 area_id 返回 `map.invalid_area_id`，成环返回 `map.cycle_detected`。
#[test]
fn create_map_validates_dag_areas_and_computes_layers() {
    let (map, receipt) =
        create_map("m-1", "w-1", sample_payload(), &catalog(), 1000, Some(10)).expect("valid map");
    assert_eq!(map.revision, 1, "新图版本应从 1 开始");
    assert_eq!(receipt.remaining_count, 4, "除终点外 4 个节点尚未完成");
    assert_eq!(receipt.fog_count, 1, "应识别 1 个迷雾节点");
    assert_eq!(
        receipt.layers.len(),
        4,
        "最长链 n_res->n_hitl->n_fog->dest 应自动分为 4 层"
    );
    assert_eq!(
        receipt.layers[3],
        vec!["dest".to_owned()],
        "终点必须位于最后一层"
    );
    assert!(
        receipt.frontier.contains(&"n_res".to_owned())
            && receipt.frontier.contains(&"n_me".to_owned()),
        "无前置阻塞的 n_res 与 n_me 应自动进入前沿"
    );
    assert!(
        !receipt.frontier.contains(&"n_hitl".to_owned()),
        "被 n_res 阻塞的 n_hitl 不应提前进入前沿"
    );

    let mut bad_area = sample_payload();
    bad_area.nodes[0].area_id = Some("area-other-ws".into());
    let err = create_map("m-2", "w-1", bad_area, &catalog(), 1000, None).unwrap_err();
    assert_eq!(
        err.code, "map.invalid_area_id",
        "跨工作空间 area_id 必须被拒"
    );

    let mut cyclic = sample_payload();
    cyclic.nodes[0].blocked_by = vec!["n_hitl".into()];
    let err = create_map("m-3", "w-1", cyclic, &catalog(), 1000, None).unwrap_err();
    assert_eq!(err.code, "map.cycle_detected", "依赖成环必须被拦截");
}

/// 场景：乐观锁冲突、整批事务回滚与 AI 三方写入主权硬守卫。
/// 数据构造：在示例地图上测试错误版本号、AI 企图修改 Me 节点、替答 HITL、伪造 Running、自动排除。
/// 执行过程：依次调用 `apply_patch` 与 `set_node_status`。
/// 预期结果：全部按规范错误码拦截，原图 revision 与节点内容完全不被脏写。
#[test]
fn ai_write_guards_and_optimistic_lock_rollback_atomically() {
    let (mut map, _) =
        create_map("m-1", "w-1", sample_payload(), &catalog(), 1000, None).expect("map");

    let conflict = apply_patch(
        &mut map,
        99,
        vec![MapPatchOp::SetNotes {
            notes: "stale".into(),
        }],
        &catalog(),
        1001,
        None,
    )
    .unwrap_err();
    assert_eq!(
        conflict.code, "map.conflict_revision",
        "版本不匹配返回冲突码"
    );
    assert_eq!(conflict.current_revision, Some(1), "冲突回执应给出当前版本");

    // 批处理第一条合法、第二条企图篡改 Me 节点，必须整批回滚。
    let err = apply_patch(
        &mut map,
        1,
        vec![
            MapPatchOp::SetNotes {
                notes: "should rollback".into(),
            },
            MapPatchOp::UpsertNode {
                node: node(
                    "n_me",
                    "AI 篡改个人项",
                    MapNodeCategory::Execution,
                    NodeActor::Ai,
                    None,
                    &[],
                ),
            },
        ],
        &catalog(),
        1002,
        None,
    )
    .unwrap_err();
    assert_eq!(
        err.code, "staff.denied.map_me_mutation",
        "AI 不得修改 Me 节点"
    );
    assert_eq!(
        map.notes, "后端改 area-os，前端改 area-web",
        "失败批次必须整批回滚"
    );
    assert_eq!(map.revision, 1, "失败批次不得推进 revision");

    let hitl_err = set_node_status(
        &mut map,
        NodeStatusUpdate {
            expected_revision: 1,
            node_id: "n_hitl".into(),
            status: NodeStatus::Done,
            summary: Some("AI 代拍板".into()),
            artifact_refs: vec![],
            reason: None,
            now_ms: 1003,
            anchor_seq: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        hitl_err.code, "staff.denied.map_hitl_resolve",
        "AI 不得替用户拍板 HITL 节点"
    );

    let forge_err = set_node_status(
        &mut map,
        NodeStatusUpdate {
            expected_revision: 1,
            node_id: "n_res".into(),
            status: NodeStatus::Running,
            summary: None,
            artifact_refs: vec![],
            reason: None,
            now_ms: 1004,
            anchor_seq: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        forge_err.code, "staff.denied.map_forge_running",
        "AI 不得伪造 Running 状态"
    );

    let excl_err = set_node_status(
        &mut map,
        NodeStatusUpdate {
            expected_revision: 1,
            node_id: "n_res".into(),
            status: NodeStatus::Excluded,
            summary: None,
            artifact_refs: vec![],
            reason: None,
            now_ms: 1005,
            anchor_seq: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        excl_err.code, "staff.denied.map_exclude",
        "AI 不得将节点标记为 Excluded"
    );
}

/// 场景：拨开迷雾（含普通多节点展开与 0 子节点直接结案）与用户排除中间节点时的下游依赖重写。
/// 数据构造：示例图 n_res -> n_hitl -> n_fog -> dest；先展开 n_fog 为 n_a -> n_b，再排除 n_a。
/// 执行过程：分别调用 `expand_fog`、`user_exclude_node`、`user_restore_node` 及空展开测试。
/// 预期结果：
///   - 展开后 dest 的 blocked_by 把 n_fog 替换为汇点 n_b，n_a 继承 n_hitl 依赖
///   - 排除 n_a 后 n_b 的 blocked_by 自动接回 n_hitl（不静默解锁），且排除项不进入 decisions_so_far
///   - 空展开迷雾将迷雾标 Done 并写入 decisions_so_far，下游 dest 自动接回 n_hitl
#[test]
fn expand_fog_and_user_exclude_rewrite_downstream_dependencies() {
    let (mut map, _) =
        create_map("m-1", "w-1", sample_payload(), &catalog(), 1000, None).expect("map");

    let receipt = expand_fog(
        &mut map,
        1,
        "n_fog",
        ExpandFogPayload {
            nodes: vec![
                node(
                    "n_a",
                    "实现回调验签",
                    MapNodeCategory::Execution,
                    NodeActor::Ai,
                    Some("area-os"),
                    &[],
                ),
                node(
                    "n_b",
                    "补齐对账单测",
                    MapNodeCategory::Execution,
                    NodeActor::Ai,
                    Some("area-os"),
                    &["n_a"],
                ),
            ],
            exit_node_ids: vec![],
            resolution_summary: None,
        },
        &catalog(),
        1100,
        Some(12),
    )
    .expect("expand fog");
    assert_eq!(receipt.fog_count, 0, "迷雾展开后不应残留迷雾");
    let n_a = map.nodes.iter().find(|n| n.id == "n_a").expect("n_a");
    assert_eq!(
        n_a.blocked_by,
        vec!["n_hitl".to_owned()],
        "展开子图入口节点必须继承原迷雾前置依赖"
    );
    let dest = map.nodes.iter().find(|n| n.id == "dest").expect("dest");
    assert!(
        dest.blocked_by.contains(&"n_b".to_owned())
            && !dest.blocked_by.contains(&"n_fog".to_owned()),
        "终点依赖应自动重写为新子图汇点 n_b：{:?}",
        dest.blocked_by
    );

    // 排除中间节点 n_a：n_b 应接回 n_hitl，不得静默提前解锁，且不写入 decisions_so_far。
    user_exclude_node(&mut map, "n_a", Some("本期不做验签".into()), 1200).expect("exclude");
    let n_b = map.nodes.iter().find(|n| n.id == "n_b").expect("n_b");
    assert_eq!(
        n_b.blocked_by,
        vec!["n_hitl".to_owned()],
        "排除中间节点必须把下游接回其前置依赖，绝不能直接丢弃依赖提前解锁"
    );
    assert_eq!(
        n_b.status,
        NodeStatus::Pending,
        "n_hitl 未完成前 n_b 保持 Pending"
    );
    assert!(
        map.decisions_so_far.is_empty(),
        "Excluded 节点绝不能写入 decisions_so_far"
    );

    user_restore_node(&mut map, "n_a", 1250).expect("restore");
    let n_a_restored = map.nodes.iter().find(|n| n.id == "n_a").expect("n_a");
    assert_eq!(
        n_a_restored.status,
        NodeStatus::Pending,
        "复原后应重新受前置约束"
    );

    // 另测 0 子节点空展开迷雾结案
    let (mut map2, _) =
        create_map("m-2", "w-2", sample_payload(), &catalog(), 1000, None).expect("map2");
    let r2 = expand_fog(
        &mut map2,
        1,
        "n_fog",
        ExpandFogPayload {
            nodes: vec![],
            exit_node_ids: vec![],
            resolution_summary: Some("调研确认复用现有对账模块".into()),
        },
        &catalog(),
        1300,
        Some(20),
    )
    .expect("empty expand fog");
    assert_eq!(r2.fog_count, 0, "空展开结案后迷雾计数归 0");
    let dest2 = map2.nodes.iter().find(|n| n.id == "dest").expect("dest2");
    assert!(
        dest2.blocked_by.contains(&"n_hitl".to_owned()),
        "空展开结案后下游应接回迷雾前置 n_hitl"
    );
    assert_eq!(
        map2.decisions_so_far.len(),
        1,
        "空展开结案结论应记入 decisions_so_far"
    );
}

/// 场景：D23（待答提问禁跳过，含 Ai 与 Hitl）与 D29（Worker 退出先标待验收，幕僚调接口验收写结论解锁）。
/// 数据构造：在示例地图上给 n_res 绑定 Worker，依次经历提问、回答恢复、Worker 退出待验收、幕僚验收标绿与失败重派。
/// 执行过程：依次调用运行时联动与 AI/用户操作函数。
/// 预期结果：
///   - 运行中 Ai 节点收到提问切 WaitingHitl，用户无法一键完成；AI 在 Worker 活跃时无法强改完成
///   - 回答后 Ai 节点恢复 Running；Worker 退出切 FinishedPendingReview（下游仍锁定）
///   - 幕僚调 `set_node_status` 标 Done 并写摘要后，n_res 记入 decisions_so_far 且 n_hitl 自动解锁 Ready
#[test]
fn worker_question_guard_and_pending_review_acceptance_flow() {
    let (mut map, _) =
        create_map("m-1", "w-1", sample_payload(), &catalog(), 1000, None).expect("map");

    // 不能向 Fog 或 Destination 派发 Worker
    assert_eq!(
        validate_dispatchable(&map, "n_fog").unwrap_err().code,
        "map.node_not_dispatchable",
        "禁止向 Fog 节点派发 Worker"
    );
    assert_eq!(
        validate_dispatchable(&map, "dest").unwrap_err().code,
        "map.node_not_dispatchable",
        "禁止向 Destination 节点派发 Worker"
    );

    bind_worker(
        &mut map,
        "n_res",
        "area-os".into(),
        42,
        "disp-1".into(),
        Some(5),
        1010,
    )
    .expect("bind");

    // 活跃运行期间 AI 不能越权覆盖状态
    let rev = map.revision;
    let active_err = set_node_status(
        &mut map,
        NodeStatusUpdate {
            expected_revision: rev,
            node_id: "n_res".into(),
            status: NodeStatus::Done,
            summary: None,
            artifact_refs: vec![],
            reason: None,
            now_ms: 1015,
            anchor_seq: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        active_err.code, "staff.denied.map_running_worker_override",
        "活跃 Worker 运行中时 AI 不能直接标 Done"
    );

    // Ai 节点中途弹出 Worker 提问 -> WaitingHitl，D23 禁止用户一键跳过
    set_worker_question(&mut map, "n_res", "q-1".into(), 1020).expect("set q");
    assert_eq!(
        user_complete_node(&mut map, "n_res", None, 1025)
            .unwrap_err()
            .code,
        "map.pending_question_blocks_complete",
        "D23：绑定待答 Worker 提问的节点禁止一键跳过"
    );

    // 回答后 Ai 节点恢复 Running
    clear_worker_question(&mut map, "q-1", Some("选方案 A".into()), 1030).expect("clear q");
    let n_res = map.nodes.iter().find(|n| n.id == "n_res").expect("n_res");
    assert_eq!(
        n_res.status,
        NodeStatus::Running,
        "回答后 Ai 节点恢复 Running"
    );

    // D29：Worker 正常退出先进入待验收，下游 n_hitl 仍锁定 Pending
    mark_worker_finished_pending_review(&mut map, "n_res", 1040).expect("pending review");
    let n_res = map.nodes.iter().find(|n| n.id == "n_res").expect("n_res");
    assert_eq!(
        n_res.worker_state,
        Some(NodeWorkerState::FinishedPendingReview),
        "退出后应处于待验收态"
    );
    let n_hitl = map.nodes.iter().find(|n| n.id == "n_hitl").expect("n_hitl");
    assert_eq!(
        n_hitl.status,
        NodeStatus::Pending,
        "待验收期间下游不得假绿解锁"
    );
    assert_eq!(
        compute_metrics(&map).review_count,
        1,
        "指标应计入 1 个待验收节点"
    );

    // 幕僚核查后调用 set_node_status 标 Done 写结论摘要 -> 自动入索引并解锁 n_hitl
    let rev = map.revision;
    set_node_status(
        &mut map,
        NodeStatusUpdate {
            expected_revision: rev,
            node_id: "n_res".into(),
            status: NodeStatus::Done,
            summary: Some("已确认协议字段与签名规则".into()),
            artifact_refs: vec!["crates/norma/src/protocol.rs".into()],
            reason: None,
            now_ms: 1050,
            anchor_seq: Some(15),
        },
    )
    .expect("staff accept");
    let n_hitl = map.nodes.iter().find(|n| n.id == "n_hitl").expect("n_hitl");
    assert_eq!(
        n_hitl.status,
        NodeStatus::Ready,
        "幕僚验收标绿后下游 n_hitl 应自动解锁"
    );
    assert_eq!(
        map.decisions_so_far.len(),
        1,
        "验收结论应自动写入 decisions_so_far"
    );
    assert_eq!(
        map.decisions_so_far[0].artifact_refs,
        vec!["crates/norma/src/protocol.rs".to_owned()],
        "产物引用应保留在结论索引里"
    );

    // 失败后节点标 Failed 且允许重派
    mark_worker_failed(&mut map, "n_res", "timeout".into(), 1060).expect("fail");
    assert!(
        validate_dispatchable(&map, "n_res").is_ok(),
        "Failed 的 AI 节点应允许用户重派"
    );
}
