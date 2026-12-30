use super::knowledge_map_layout::{
    clamped_fit_scale, compute_dag_layout, relative_rect, FIT_MIN_SCALE,
};
use gpui::{point, px, size, Bounds};
use norma::protocol::{
    DecisionActor, KnowledgeMap, MapDecisionGist, MapNode, MapNodeCategory, NodeActor, NodeStatus,
};

fn sample_map() -> KnowledgeMap {
    let mk = |id: &str, cat: MapNodeCategory, status: NodeStatus, deps: &[&str]| MapNode {
        id: id.into(),
        title: id.into(),
        question_or_goal: String::new(),
        category: cat,
        actor: NodeActor::Ai,
        area_id: None,
        project_name_snapshot: None,
        status,
        blocked_by: deps.iter().map(|s| (*s).to_owned()).collect(),
        resolution_summary: None,
        artifact_refs: Vec::new(),
        card_ref: None,
        dispatch_id: None,
        pending_proposal_id: None,
        pending_question_id: None,
        worker_state: None,
        failure_reason: None,
        exclusion_reason: None,
        anchor_message_seq: None,
        updated_by: DecisionActor::Staff,
    };
    KnowledgeMap {
        delivery: Default::default(),
        host_schedule: None,
        id: "m-1".into(),
        wish_id: "w-1".into(),
        area_id: None,
        destination_id: "dest".into(),
        destination_summary: "示例知识地图".into(),
        notes: String::new(),
        revision: 1,
        decisions_so_far: vec![MapDecisionGist {
            node_id: "n1".into(),
            title: "n1".into(),
            summary: "已定架构".into(),
            artifact_refs: Vec::new(),
            resolved_at_ms: 0,
            anchor_message_seq: None,
        }],
        nodes: vec![
            mk("n1", MapNodeCategory::Research, NodeStatus::Done, &[]),
            mk("n2", MapNodeCategory::Execution, NodeStatus::Ready, &["n1"]),
            mk("n3", MapNodeCategory::Fog, NodeStatus::Ready, &["n1"]),
            mk(
                "dest",
                MapNodeCategory::Destination,
                NodeStatus::Pending,
                &["n2", "n3"],
            ),
        ],
        updated_at_ms: 0,
        execution_approved: false,
        default_agent: None,
        worker_config: None,
    }
}

/// 场景：知识地图竖图自上而下收敛、横图自左向右收敛，且并排节点不重叠。
/// 数据构造：4 节点菱形 DAG（n1 -> n2/n3 -> dest）。
/// 执行过程：分别调用 `compute_dag_layout(false)` 与 `compute_dag_layout(true)` 核验坐标顺序。
/// 预期结果：竖图 `y(n1) < y(n2) == y(n3) < y(dest)` 且 `n2`、`n3` 横向不交叠；横图 `x(n1) < x(n2) == x(n3) < x(dest)`。
#[test]
fn knowledge_map_layout_converges_without_overlap() {
    let map = sample_map();
    let v = compute_dag_layout(&map, false, 1.0);
    let (v1, v2, v3, vd) = (
        v.positions["n1"],
        v.positions["n2"],
        v.positions["n3"],
        v.positions["dest"],
    );
    assert!(
        v1.bottom() < v2.y && v2.bottom() < vd.y,
        "竖图必须自上而下收敛指向终点：{v1:?} / {v2:?} / {vd:?}"
    );
    assert!(
        v2.right() < v3.x || v3.right() < v2.x,
        "同层并行节点横向必须无重叠：{v2:?} / {v3:?}"
    );

    let h = compute_dag_layout(&map, true, 1.0);
    let (h1, h2, h3, hd) = (
        h.positions["n1"],
        h.positions["n2"],
        h.positions["n3"],
        h.positions["dest"],
    );
    assert!(
        h1.right() < h2.x && h2.right() < hd.x,
        "横图必须自左向右收敛指向终点：{h1:?} / {h2:?} / {hd:?}"
    );
    assert!(
        h2.bottom() < h3.y || h3.bottom() < h2.y,
        "横图同层并行节点纵向必须无重叠：{h2:?} / {h3:?}"
    );
}

/// 场景：验证 `on_children_prepainted` 原点换算与 Fit-to-View `0.65` 缩放下限（D26）。
/// 数据构造：非零画布原点 `(120, 84)`、子节点绝对边界 `(180, 144, 160x74)`；超大内容 `2400x1200` 匹配 `900x500` 视口。
/// 执行过程：计算相对矩形与 Fit-to-View 缩放因子。
/// 预期结果：局部坐标精准减去画布原点得 `(60, 60)`；超大画布缩放不低于 `0.65`，小画布不放大超过 `1.0`。
#[test]
fn prepainted_origin_subtraction_and_fit_scale_floor() {
    let child = Bounds::new(point(px(180.0), px(144.0)), size(px(160.0), px(74.0)));
    let local = relative_rect(child, point(px(120.0), px(84.0)));
    assert_eq!(local.x, 60.0, "必须精确减去 canvas 原点 x");
    assert_eq!(local.y, 60.0, "必须精确减去 canvas 原点 y");
    assert_eq!(local.w, 160.0, "子节点宽度保持不变");
    assert_eq!(local.h, 74.0, "子节点高度保持不变");

    let huge = clamped_fit_scale(2400.0, 1200.0, 900.0, 500.0);
    assert_eq!(
        huge, FIT_MIN_SCALE,
        "超大知识地图 Fit-to-View 必须钳位在 0.65 下限避免字体发虚"
    );
    let tiny = clamped_fit_scale(300.0, 180.0, 1200.0, 700.0);
    assert_eq!(tiny, 1.0, "小图 Fit-to-View 不得放大超过 1.0");
}

/// 场景：已同意持续推进的地图只在到达人工决策节点或终点验收时推送聊天决策卡，AI 节点就绪时不打扰用户。
/// 数据构造：4 节点地图，先后将节点状态置为「仅 AI 就绪」「Hitl 就绪」「Hitl 挂未答问题」「全部前置完成待终点验收」。
/// 执行过程：依次调用 `workspace_decision_cards::actionable_human_checkpoint` 断言返回结果。
/// 预期结果：仅 AI 就绪返回 `None`；Hitl 就绪返回 `Some((hitl, false))`；挂未答问题返回 `None`；前置全完成返回 `Some((dest, true))`。
#[test]
fn actionable_human_checkpoint_only_triggers_for_human_gates_and_final_acceptance() {
    use super::workspace_decision_cards::actionable_human_checkpoint;

    let mut map = sample_map();
    map.execution_approved = true;
    assert!(
        actionable_human_checkpoint(&map).is_none(),
        "仅 AI 节点就绪时不得推人工决策卡打扰用户"
    );

    map.nodes[1].actor = NodeActor::Hitl;
    assert!(
        actionable_human_checkpoint(&map).is_none(),
        "另有可执行 AI 节点时延后人工决策"
    );
    map.nodes[2].status = NodeStatus::Done;
    let gate = actionable_human_checkpoint(&map).expect("Hitl 就绪节点必须触发人工决策卡");
    assert_eq!(gate.0.id, "n2", "应命中就绪的 Hitl 节点 n2");
    assert!(!gate.1, "普通 Hitl 决策节点不应误标为终点验收");

    map.nodes[1].pending_question_id = Some("q-1".into());
    assert!(
        actionable_human_checkpoint(&map).is_none(),
        "挂接未答 Worker 问题时由问答流处理，不重复弹决策卡"
    );

    map.nodes[1].pending_question_id = None;
    map.nodes[1].status = NodeStatus::Done;
    assert!(
        actionable_human_checkpoint(&map).is_none(),
        "终点尚未就绪时不能验收"
    );
    map.nodes[3].status = NodeStatus::Ready;
    let accept = actionable_human_checkpoint(&map).expect("全部前置完成后必须触发终点验收卡");
    assert_eq!(accept.0.id, "dest", "应命中终点验收节点 dest");
    assert!(accept.1, "终点节点必须标记为最终验收");
}

/// 目录外请求被拒绝后，会话仍保活。让同一张图依次处于执行、审批、提问、暂停、失败和完成，
/// 雷达每次必须保留一张准确标注的卡片，只有实际执行时才能计入在跑数量。
#[test]
fn map_worker_radar_preserves_status_after_permission_denial() {
    use super::MultisoulApp;
    use norma::protocol::MapWorkerStatus;
    let dir = tempfile::tempdir().expect("隔离目录");
    let mut test = gpui::TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| {
        MultisoulApp::new_with_pty_factory_and_database_paths(
            cx,
            Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
            storage::DatabasePaths::isolated_test(dir.path()),
        )
    });
    host.update(cx, |app, cx| {
        app.desktop_workspace.active_id = Some("ws".into());
        app.staff.ws.reset_for_workspace(Some("ws".into()));
        let mut map = sample_map();
        map.nodes[1].status = NodeStatus::Running;
        app.staff.ws.focused_map_id = Some(map.id.clone());
        app.staff.ws.maps.insert(map.id.clone(), map);
        for (status, label) in [
            (MapWorkerStatus::Running, "staff.map_worker.status_running"),
            (
                MapWorkerStatus::WaitingPermission,
                "staff.map_worker.status_waiting_permission",
            ),
            (
                MapWorkerStatus::WaitingQuestion,
                "staff.map_worker.status_waiting_question",
            ),
            (
                MapWorkerStatus::PausedHitl,
                "staff.map_worker.status_paused",
            ),
            (MapWorkerStatus::Failed, "staff.map_worker.status_failed"),
            (
                MapWorkerStatus::Completed,
                "staff.map_worker.status_completed",
            ),
        ] {
            let run = serde_json::from_value(serde_json::json!({
                "map_id":"m-1", "run_id":"test", "backend":"claude", "status":status,
                "started_at_ms":1, "last_activity_ms":2
            }))
            .expect("还原 Worker 状态");
            app.staff.ws.map_worker_runs.insert("m-1".into(), run);
            let shown = app.display_worker_map().expect("取得显示副本");
            assert_eq!(
                shown.nodes[1].status,
                if status.is_active() {
                    NodeStatus::Running
                } else {
                    NodeStatus::Failed
                },
                "停止后未核实的节点不能待验收"
            );
            assert_eq!(shown.nodes[1].worker_state, None, "中断不得伪造交卷");
            assert_eq!(
                app.staff.ws.maps["m-1"].nodes[1].status,
                NodeStatus::Running,
                "展示不能改写原图"
            );
            let cards = app.collect_workspace_active_workers(cx);
            assert_eq!(cards.len(), 1, "每张图只保留一张卡片");
            let activity = cards[0].activity;
            assert_eq!(
                activity.is_running(),
                status == MapWorkerStatus::Running,
                "{status:?} 的在跑数量错误"
            );
            assert_eq!(
                activity.needs_input(),
                matches!(
                    status,
                    MapWorkerStatus::WaitingPermission | MapWorkerStatus::WaitingQuestion
                ),
                "{status:?} 的待处理数量错误"
            );
            assert_eq!(
                activity.appearance(&app.staff_theme()).0,
                label,
                "{status:?} 必须与推进图的状态一致"
            );
        }
        app.staff.ws.map_worker_runs.clear();
        app.staff.ws.maps.get_mut("m-1").unwrap().nodes[1].status = NodeStatus::WaitingHitl;
        let cards = app.collect_workspace_active_workers(cx);
        assert_eq!(
            cards
                .iter()
                .filter(|card| card.activity.needs_input())
                .count(),
            1,
            "仅有待回答的节点时也应提示用户"
        );
    });
}

/// 后台目录外审批切回前若切换语言，审批原因、权限轨迹和回合结束耗时都应按当前语言展示。
/// 模拟英文界面读取中文诊断记录，不得改写工具路径、模型正文或已持久化的原始记录。
#[test]
fn map_worker_approval_and_turn_labels_follow_ui_language() {
    use super::map_worker_copy::{permission_reason, trace_copy};
    use norma::protocol::{MapWorkerTraceEntry, MapWorkerTraceKind};
    use ui::i18n::Locale;
    let reason = "读取路径超出本项目白名单目录";
    let mut entry = MapWorkerTraceEntry {
        seq: 1,
        at_ms: 1,
        kind: MapWorkerTraceKind::Permission,
        title: "权限请求：等待用户确认".into(),
        detail: format!("Read：/tmp/合同.txt\n原因：{reason}"),
        status: None,
    };
    let (title, detail) = trace_copy(&entry, Locale::En);
    assert_eq!(title, "Awaiting approval", "状态标题随界面语言切换");
    assert!(
        detail.contains("/tmp/合同.txt") && detail.contains(&permission_reason(reason, Locale::En)),
        "原路径和审批原因应在执行流中保留"
    );
    assert_eq!(
        permission_reason(reason, Locale::ZhCn),
        reason,
        "切回中文恢复审批原因"
    );
    entry.kind = MapWorkerTraceKind::TurnEnd;
    entry.title = "本轮结束".into();
    entry.detail = "stopReason=end_turn，用时 134 毫秒".into();
    let (_, timing) = trace_copy(&entry, Locale::En);
    assert_eq!(
        timing, "stopReason=end_turn · 134 ms",
        "保留停止原因和毫秒数"
    );
    entry.kind = MapWorkerTraceKind::Message;
    assert_eq!(
        trace_copy(&entry, Locale::En),
        (entry.title, entry.detail),
        "模型正文即便与系统诊断相同也不翻译"
    );
}

/// 授权、撤权和自动批准三种宿主记录随界面语言翻译。模型复述同一键名时，
/// 标题与工具入参均应保持原文，避免把模型消息显示成真实的授权记录。
#[test]
fn map_worker_autonomy_trace_labels_are_localized_only_for_host_events() {
    use super::map_worker_copy::trace_copy;
    use norma::protocol::{MapWorkerTraceEntry, MapWorkerTraceKind};
    use ui::i18n::Locale;

    for (kind, key, zh, en) in [
        (
            MapWorkerTraceKind::System,
            "staff.map_worker.full_enabled",
            "已开始完全自主执行",
            "Full autonomy started",
        ),
        (
            MapWorkerTraceKind::Permission,
            "staff.map_worker.full_allowed",
            "完全自主 · 已自动批准",
            "Full autonomy · Auto-approved",
        ),
        (
            MapWorkerTraceKind::System,
            "staff.map_worker.full_revoked",
            "已停止自动批准工具请求",
            "Automatic tool approvals stopped",
        ),
    ] {
        let mut entry = MapWorkerTraceEntry {
            seq: 1,
            at_ms: 1,
            kind,
            title: key.into(),
            detail: "Read /tmp/文档".into(),
            status: None,
        };
        for (locale, expected) in [(Locale::ZhCn, zh), (Locale::En, en)] {
            assert_eq!(
                trace_copy(&entry, locale),
                (expected.into(), entry.detail.clone()),
                "宿主事件 {key} 须按语言翻译且保留工具详情"
            );
        }
        entry.kind = MapWorkerTraceKind::Message;
        assert_eq!(
            trace_copy(&entry, Locale::En),
            (entry.title, entry.detail),
            "模型消息不能伪装成授权记录"
        );
    }
}

/// 从目标进入总览时，即使还有一张可用的图，也不应回退选中它。完成的一条与仍开放的一条共计两条，已删除项不参与统计。
#[test]
fn radar_clears_selection_and_counts_wishes_instead_of_nodes() {
    use super::workspace_state::WorkspaceStaffState;
    let wishes = serde_json::from_value(serde_json::json!([
        {"id":"w-1","title":"目标","owner":"agent","status":"open","map_id":"m-1","created_at_ms":1,"updated_at_ms":1},
        {"id":"done","title":"完成","owner":"me","status":"done","created_at_ms":1,"updated_at_ms":1},
        {"id":"deleted","title":"已删除","owner":"me","status":"archived","created_at_ms":1,"updated_at_ms":1}
    ])).expect("构造三条愿望");
    let mut ws = WorkspaceStaffState {
        wishes,
        maps: [("m-1".into(), sample_map())].into(),
        focused_wish_id: Some("w-1".into()),
        focused_map_id: Some("m-1".into()),
        selected_node_id: Some("n1".into()),
        map_worker_drawer_open: true,
        ..Default::default()
    };
    ws.show_radar();
    assert_eq!(ws.radar_progress(), (1, 2, 0), "只纳入有效愿望");
    assert!(ws.focused_wish().is_none(), "总览不高亮首项");
    assert!(ws.focused_map().is_none(), "总览不聚焦任何图");
    assert!(
        ws.selected_node_id.is_none() && !ws.map_worker_drawer_open,
        "旧节点和执行流不得跟随到下一张图"
    );
}

/// 同一愿望有两个节点交卷时只计一项。两节点收尾后，终点就绪仍计一项，
/// 普通暂停、愿望完成或归档则不计。总数只在归档时由 1 降为 0。
#[test]
fn radar_counts_each_wish_awaiting_review_once() {
    use super::workspace_state::WorkspaceStaffState;
    use norma::protocol::{NodeWorkerState, WishStatus};

    let mut ws = WorkspaceStaffState {
        wishes: serde_json::from_value(serde_json::json!([{
            "id":"w-1","title":"目标","owner":"agent","status":"open","map_id":"m-1",
            "created_at_ms":1,"updated_at_ms":1
        }]))
        .expect("构造有推进图的愿望"),
        ..Default::default()
    };
    let mut map = sample_map();
    map.execution_approved = true;
    ws.maps.insert(map.id.clone(), map.clone());
    ws.map_worker_runs.insert(
        map.id.clone(),
        serde_json::from_value(serde_json::json!({
            "map_id":"m-1", "run_id":"r", "backend":"claude", "status":"paused_hitl",
            "started_at_ms":1, "last_activity_ms":2
        }))
        .expect("构造暂停的 Worker"),
    );
    assert_eq!(ws.radar_progress(), (0, 1, 0), "暂停时仍有未完成的前置节点");
    for node in &mut map.nodes[1..3] {
        node.status = NodeStatus::Running;
        node.worker_state = Some(NodeWorkerState::FinishedPendingReview);
    }
    ws.maps.insert(map.id.clone(), map.clone());
    assert_eq!(ws.radar_progress(), (0, 1, 1), "两次交卷只计一个愿望");
    for node in &mut map.nodes[1..3] {
        node.status = NodeStatus::Done;
        node.worker_state = None;
    }
    map.nodes[3].status = NodeStatus::Ready;
    ws.maps.insert(map.id.clone(), map);
    assert_eq!(ws.radar_progress(), (0, 1, 1), "终点待验收");
    ws.wishes[0].status = WishStatus::Done;
    assert_eq!(ws.radar_progress(), (1, 1, 0), "已完成愿望不再待验收");
    ws.wishes[0].status = WishStatus::Archived;
    assert_eq!(ws.radar_progress(), (0, 0, 0), "已归档愿望不参与统计");
}
