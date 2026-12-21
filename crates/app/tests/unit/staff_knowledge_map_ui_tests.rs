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
    map.nodes[2].status = NodeStatus::Done;
    let accept = actionable_human_checkpoint(&map).expect("全部前置完成后必须触发终点验收卡");
    assert_eq!(accept.0.id, "dest", "应命中终点验收节点 dest");
    assert!(accept.1, "终点节点必须标记为最终验收");
}
