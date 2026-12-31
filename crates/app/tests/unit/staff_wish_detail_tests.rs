use super::matters::visible_matter_node;
use super::wish_detail::node_status_label;
use norma::protocol::{
    DecisionActor, KnowledgeMap, MapNode, MapNodeCategory, NodeActor, NodeStatus, NodeWorkerState,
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
        destination_summary: "示例计划".into(),
        notes: String::new(),
        revision: 1,
        decisions_so_far: Vec::new(),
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

/// 场景：验证移除推进图后，总览与节点对话仍通过 `wish_detail::node_status_label` 映射全部状态。
/// 数据构造：复用 4 节点 `sample_map` 的 `n2` 节点，依次覆盖 Pending、Ready、Running、FinishedPendingReview（hosted/非 hosted）、WaitingHitl、Failed（普通与 needs_check）、Done、Excluded、Fog（未完成/已完成）。
/// 执行过程：分别调用 `node_status_label(&node, hosted)` 并核对返回文案。
/// 预期结果：每种状态均返回对应本地化文案，hosted 复核状态与非 hosted 状态明确区分。
#[test]
fn wish_detail_node_status_label_covers_active_review_and_failure_states() {
    let mut map = sample_map();
    let node = &mut map.nodes[1];

    node.status = NodeStatus::Pending;
    assert_eq!(
        node_status_label(node, false),
        ui::i18n::text("staff.map.status_pending"),
        "等待前置节点应展示等待前置"
    );

    node.status = NodeStatus::Ready;
    assert_eq!(
        node_status_label(node, false),
        ui::i18n::text("staff.map.status_ready"),
        "就绪节点应展示前沿可推进"
    );

    node.status = NodeStatus::Running;
    node.worker_state = None;
    assert_eq!(
        node_status_label(node, false),
        ui::i18n::text("staff.map.status_running"),
        "运行中节点应展示执行中文案"
    );

    node.worker_state = Some(NodeWorkerState::FinishedPendingReview);
    assert_eq!(
        node_status_label(node, false),
        ui::i18n::text("staff.map.status_pending_review"),
        "非托管图交卷节点应展示待验收"
    );
    assert_eq!(
        node_status_label(node, true),
        ui::i18n::text("staff.map_worker.checking"),
        "托管图交卷节点应展示复核中"
    );

    node.worker_state = None;
    node.status = NodeStatus::WaitingHitl;
    assert_eq!(
        node_status_label(node, false),
        ui::i18n::text("staff.map.status_waiting_hitl"),
        "等待拍板节点应展示待你拍板"
    );

    node.status = NodeStatus::Failed;
    node.failure_reason = Some("boom".into());
    assert_eq!(
        node_status_label(node, false),
        ui::i18n::text("staff.map.status_failed"),
        "普通失败节点应展示执行失败"
    );

    node.failure_reason = Some("staff.map_worker.needs_check".into());
    assert_eq!(
        node_status_label(node, false),
        ui::i18n::text("staff.map_worker.needs_check"),
        "未核实失败节点应展示待核对"
    );

    node.status = NodeStatus::Excluded;
    node.failure_reason = None;
    assert_eq!(
        node_status_label(node, false),
        ui::i18n::text("staff.map.status_excluded"),
        "已排除节点应展示已排除"
    );

    node.status = NodeStatus::Done;
    assert_eq!(
        node_status_label(node, false),
        ui::i18n::text("staff.map.status_done"),
        "已完成节点应展示已完成"
    );

    let fog = &mut map.nodes[2];
    assert_eq!(
        node_status_label(fog, false),
        ui::i18n::text("staff.map.status_fog"),
        "未完成的迷雾节点应展示战争迷雾文案"
    );
    fog.status = NodeStatus::Done;
    assert_eq!(
        node_status_label(fog, false),
        ui::i18n::text("staff.map.status_done"),
        "已完成的迷雾节点应展示已完成"
    );
}

/// 场景：验证事项总览列表仅展示可执行/人工关卡步骤，不暴露 Fog、Excluded 与 Destination。
/// 数据构造：在 `sample_map` 基础上加入 `Grilling` 人工关卡和 `Excluded` 节点。
/// 执行过程：逐个调用 `matters::visible_matter_node`。
/// 预期结果：Research、Execution、Grilling 返回 `true`；Fog、Excluded、Destination 返回 `false`。
#[test]
fn matter_overview_hides_fog_excluded_and_destination_nodes() {
    let map = sample_map();
    let mut gate = map.nodes[1].clone();
    gate.id = "gate".into();
    gate.category = MapNodeCategory::Grilling;
    gate.actor = NodeActor::Hitl;
    let mut excluded = map.nodes[1].clone();
    excluded.id = "excluded".into();
    excluded.status = NodeStatus::Excluded;

    assert!(visible_matter_node(&map.nodes[0]), "调研节点应可见");
    assert!(visible_matter_node(&map.nodes[1]), "执行节点应可见");
    assert!(visible_matter_node(&gate), "人工关卡 Grilling 应可见");
    assert!(
        !visible_matter_node(&map.nodes[2]),
        "未展开的 Fog 节点不可暴露到总览编辑/执行列表"
    );
    assert!(
        !visible_matter_node(&map.nodes[3]),
        "终点节点不应作为普通子任务"
    );
    assert!(!visible_matter_node(&excluded), "已排除节点不应显示");
}
