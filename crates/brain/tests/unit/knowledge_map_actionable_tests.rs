use super::*;
use crate::knowledge_map::{
    create_map, set_node_status_as_worker, NodeStatusUpdate, WorkspaceAreaCatalog,
};
use norma::protocol::{ChartMapPayload, MapNodeInput};

/// 场景：验证 HITL 拍板后判断是否需要续跑专属 ACP MapWorker。
/// 数据构造：构造含前置已满足的 AI 迷雾图、被人工阻塞的迷雾图及仅剩终点图。
/// 执行过程：分别调用 `has_actionable_ai_work` 核验正负分支。
/// 预期结果：存在 Ready AI 节点或前置已满足的 AI 迷雾节点返回 true；被人工阻塞或仅剩终点返回 false。
#[test]
fn has_actionable_ai_work_detects_ready_ai_and_unblocked_fog_only() {
    let mk = |id: &str, cat: MapNodeCategory, actor: NodeActor, deps: &[&str]| MapNodeInput {
        id: id.into(),
        title: id.into(),
        question_or_goal: String::new(),
        category: cat,
        actor,
        area_id: None,
        blocked_by: deps.iter().map(|d| (*d).into()).collect(),
    };
    let build = |id: &str, nodes: Vec<MapNodeInput>| {
        let payload = ChartMapPayload {
            destination_summary: "目标".into(),
            notes: String::new(),
            area_id: None,
            nodes,
        };
        create_map(
            id,
            "wish-1",
            payload,
            &WorkspaceAreaCatalog::default(),
            100,
            None,
        )
        .expect("建图成功")
        .0
    };
    let mut map = build(
        "map-fog-resume",
        vec![
            mk("n_research", MapNodeCategory::Research, NodeActor::Ai, &[]),
            mk(
                "n_design",
                MapNodeCategory::Grilling,
                NodeActor::Hitl,
                &["n_research"],
            ),
            mk(
                "n_fog",
                MapNodeCategory::Fog,
                NodeActor::Ai,
                &["n_research"],
            ),
            mk(
                "n_exec",
                MapNodeCategory::Execution,
                NodeActor::Ai,
                &["n_design", "n_fog"],
            ),
            mk(
                "dest",
                MapNodeCategory::Destination,
                NodeActor::Hitl,
                &["n_exec"],
            ),
        ],
    );
    assert!(
        has_actionable_ai_work(&map),
        "初始存在 Ready AI 节点应返回 true"
    );
    let rev = map.revision;
    set_node_status_as_worker(
        &mut map,
        NodeStatusUpdate {
            expected_revision: rev,
            node_id: "n_research".into(),
            status: NodeStatus::Done,
            summary: Some("ok".into()),
            artifact_refs: vec![],
            reason: None,
            now_ms: 101,
            anchor_seq: None,
        },
    )
    .expect("n_research done");
    user_complete_node(&mut map, "n_design", Some("拍板通过".into()), 102).expect("n_design");
    assert!(
        has_actionable_ai_work(&map),
        "n_design 完成后，前置已满足的 AI 迷雾节点应触发 MapWorker 续跑"
    );

    let mut blocked = build(
        "map-blocked-fog",
        vec![
            mk("n_gate", MapNodeCategory::Grilling, NodeActor::Hitl, &[]),
            mk("n_fog", MapNodeCategory::Fog, NodeActor::Ai, &["n_gate"]),
            mk(
                "dest",
                MapNodeCategory::Destination,
                NodeActor::Hitl,
                &["n_fog"],
            ),
        ],
    );
    assert!(
        !has_actionable_ai_work(&blocked),
        "迷雾被未完成人工节点阻塞时不得误唤醒 Worker"
    );
    for node in &mut blocked.nodes {
        node.status = if node.id == "dest" {
            NodeStatus::Ready
        } else {
            NodeStatus::Done
        };
    }
    assert!(
        !has_actionable_ai_work(&blocked),
        "仅剩人工终点时不得误唤醒 Worker"
    );
}
