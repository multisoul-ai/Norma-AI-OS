//! 知识地图的用户独占操作与宿主运行时事件自动联动。

use super::ops::{rewrite_dependents, upsert_decision_gist};
use super::{recompute_readiness, MapError, MapReceipt};
use norma::protocol::{
    DecisionActor, KnowledgeMap, MapNodeCategory, NodeActor, NodeStatus, NodeWorkerState,
};

/// 判定推进图是否存在可由专属 ACP MapWorker 立即续推的 AI 工作：
/// 1) 存在 `Ready` 状态的非终点 AI 节点；或
/// 2) 存在所有前置依赖均已 `Done`/`Excluded` 的 AI 迷雾节点（MapWorker 拥有 `expand-fog` 权限）。
pub fn has_actionable_ai_work(map: &KnowledgeMap) -> bool {
    let dep_satisfied = |dep: &str| {
        map.nodes
            .iter()
            .find(|n| n.id == dep)
            .is_some_and(|n| matches!(n.status, NodeStatus::Done | NodeStatus::Excluded))
    };
    map.nodes.iter().any(|n| {
        if n.actor != NodeActor::Ai || n.category == MapNodeCategory::Destination {
            return false;
        }
        if n.category == MapNodeCategory::Fog {
            matches!(n.status, NodeStatus::Pending | NodeStatus::Ready)
                && n.blocked_by.iter().all(|dep| dep_satisfied(dep))
        } else {
            n.status == NodeStatus::Ready
        }
    })
}

/// 校验节点是否允许派发 Worker：仅 `Ai` 节点、非迷雾/终点、且处于 `Ready` 或 `Failed`。
pub fn validate_dispatchable(map: &KnowledgeMap, node_id: &str) -> Result<(), MapError> {
    if map.host_schedule.is_some() {
        return Err(super::hosted::error(super::hosted::MANAGED));
    }
    let node = map.nodes.iter().find(|n| n.id == node_id).ok_or_else(|| {
        MapError::new(
            "map.node_not_found",
            format!("node `{node_id}` not found"),
            "Check node ids via `norma brain map get`",
        )
    })?;
    if node.actor != NodeActor::Ai
        || matches!(
            node.category,
            MapNodeCategory::Fog | MapNodeCategory::Destination
        )
        || !matches!(node.status, NodeStatus::Ready | NodeStatus::Failed)
    {
        return Err(MapError::new(
            "map.node_not_dispatchable",
            format!(
                "node `{node_id}` (actor={:?}, category={:?}, status={:?}) cannot be dispatched",
                node.actor, node.category, node.status
            ),
            "Only Ready or Failed AI non-fog nodes can be dispatched to a Worker",
        ));
    }
    Ok(())
}

/// 用户手动确认完成节点（支持 `Me`、无待答提问 `Hitl` 与「待验收」手工兜底）。
/// D23 硬守卫：凡 `pending_question_id.is_some()`（含 `Ai`/`Hitl`）严禁一键跳过。
pub fn user_complete_node(
    map: &mut KnowledgeMap,
    node_id: &str,
    summary: Option<String>,
    now_ms: i64,
) -> Result<MapReceipt, MapError> {
    if map.host_schedule.is_some() {
        if super::hosted::validate(map)?.control != norma::protocol::HostControl::AwaitingAcceptance
            || node_id != map.destination_id
            || map.nodes.iter().any(|n| n.pending_question_id.is_some())
        {
            return Err(super::hosted::error(super::hosted::MANAGED));
        }
        let host = map
            .host_schedule
            .as_mut()
            .ok_or_else(|| super::hosted::error(super::hosted::MANAGED))?;
        host.control = norma::protocol::HostControl::Accepted;
        host.pending_notice = None;
    }
    let target = map
        .nodes
        .iter_mut()
        .find(|n| n.id == node_id)
        .ok_or_else(|| {
            MapError::new(
                "map.node_not_found",
                format!("node `{node_id}` not found"),
                "Node does not exist",
            )
        })?;
    if target.pending_question_id.is_some() {
        return Err(MapError::new(
            "map.pending_question_blocks_complete",
            format!("node `{node_id}` has a pending Worker question"),
            "Answer the Worker question in chat instead of skipping the node",
        ));
    }
    if target.category == MapNodeCategory::Fog {
        return Err(MapError::new(
            "map.not_a_fog_node",
            format!("fog node `{node_id}` must be expanded before completing"),
            "Use expand-fog to clarify this fog node",
        ));
    }
    target.status = NodeStatus::Done;
    target.worker_state = None;
    target.failure_reason = None;
    target.updated_by = DecisionActor::User;
    let gist = summary
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("用户已确认完成「{}」", target.title));
    target.resolution_summary = Some(gist.clone());
    let title = target.title.clone();
    let refs = target.artifact_refs.clone();
    let seq = target.anchor_message_seq;
    upsert_decision_gist(map, node_id, title, gist, refs, now_ms, seq);
    recompute_readiness(map);
    map.revision += 1;
    map.updated_at_ms = now_ms;
    Ok(MapReceipt::from_map(map, vec![node_id.to_owned()]))
}

/// 用户将节点置为 `Excluded`（范围外）：自动把下游 `blocked_by` 接回该节点的前置依赖，绝不写入 `decisions_so_far`。
pub fn user_exclude_node(
    map: &mut KnowledgeMap,
    node_id: &str,
    reason: Option<String>,
    now_ms: i64,
) -> Result<MapReceipt, MapError> {
    let pos = map
        .nodes
        .iter()
        .position(|n| n.id == node_id)
        .ok_or_else(|| {
            MapError::new(
                "map.node_not_found",
                format!("node `{node_id}` not found"),
                "Node does not exist",
            )
        })?;
    if map.nodes[pos].category == MapNodeCategory::Destination {
        return Err(MapError::new(
            "map.missing_destination",
            "cannot exclude the destination node",
            "Archive the wish instead",
        ));
    }
    super::hosted::editable(map, node_id, false)?;
    let prereqs = map.nodes[pos].blocked_by.clone();
    map.nodes[pos].status = NodeStatus::Excluded;
    map.nodes[pos].worker_state = None;
    map.nodes[pos].exclusion_reason = reason;
    map.nodes[pos].updated_by = DecisionActor::User;
    map.decisions_so_far.retain(|gist| gist.node_id != node_id);
    if map.host_schedule.is_none() {
        rewrite_dependents(&mut map.nodes, node_id, &prereqs);
    }
    recompute_readiness(map);
    map.revision += 1;
    map.updated_at_ms = now_ms;
    Ok(MapReceipt::from_map(map, vec![node_id.to_owned()]))
}

pub fn user_restore_node(
    map: &mut KnowledgeMap,
    node_id: &str,
    now_ms: i64,
) -> Result<MapReceipt, MapError> {
    super::hosted::editable(map, node_id, true)?;
    let target = map
        .nodes
        .iter_mut()
        .find(|n| n.id == node_id)
        .ok_or_else(|| {
            MapError::new(
                "map.node_not_found",
                format!("node `{node_id}` not found"),
                "Node does not exist",
            )
        })?;
    if target.status != NodeStatus::Excluded {
        return Ok(MapReceipt::from_map(map, Vec::new()));
    }
    target.status = NodeStatus::Pending;
    target.exclusion_reason = None;
    target.updated_by = DecisionActor::User;
    recompute_readiness(map);
    map.revision += 1;
    map.updated_at_ms = now_ms;
    Ok(MapReceipt::from_map(map, vec![node_id.to_owned()]))
}

pub fn bind_worker(
    map: &mut KnowledgeMap,
    node_id: &str,
    area_id: String,
    card_id: u64,
    dispatch_id: String,
    anchor_seq: Option<u64>,
    now_ms: i64,
) -> Result<MapReceipt, MapError> {
    validate_dispatchable(map, node_id)?;
    let target = map
        .nodes
        .iter_mut()
        .find(|n| n.id == node_id)
        .expect("validated node exists");
    target.area_id = Some(area_id.clone());
    target.card_ref = Some((area_id, card_id));
    target.pending_question_id = None;
    target.dispatch_id = Some(dispatch_id);
    target.pending_proposal_id = None;
    target.failure_reason = None;
    target.status = NodeStatus::Running;
    target.worker_state = Some(NodeWorkerState::Active);
    target.updated_by = DecisionActor::Runtime;
    if anchor_seq.is_some() {
        target.anchor_message_seq = anchor_seq;
    }
    map.revision += 1;
    map.updated_at_ms = now_ms;
    Ok(MapReceipt::from_map(map, vec![node_id.to_owned()]))
}

pub fn attach_proposal(
    map: &mut KnowledgeMap,
    node_id: &str,
    proposal_id: u64,
    now_ms: i64,
) -> Result<MapReceipt, MapError> {
    let target = map
        .nodes
        .iter_mut()
        .find(|n| n.id == node_id)
        .ok_or_else(|| MapError::new("map.node_not_found", node_id, "Check node id"))?;
    target.pending_proposal_id = Some(proposal_id);
    target.updated_by = DecisionActor::Runtime;
    map.revision += 1;
    map.updated_at_ms = now_ms;
    Ok(MapReceipt::from_map(map, vec![node_id.to_owned()]))
}

pub fn clear_proposal(map: &mut KnowledgeMap, proposal_id: u64, now_ms: i64) -> Option<MapReceipt> {
    let mut changed = Vec::new();
    for node in &mut map.nodes {
        if node.pending_proposal_id == Some(proposal_id) {
            node.pending_proposal_id = None;
            node.updated_by = DecisionActor::Runtime;
            changed.push(node.id.clone());
        }
    }
    if changed.is_empty() {
        return None;
    }
    map.revision += 1;
    map.updated_at_ms = now_ms;
    Some(MapReceipt::from_map(map, changed))
}

pub fn set_worker_question(
    map: &mut KnowledgeMap,
    node_id: &str,
    question_id: String,
    now_ms: i64,
) -> Result<MapReceipt, MapError> {
    let target = map
        .nodes
        .iter_mut()
        .find(|n| n.id == node_id)
        .ok_or_else(|| MapError::new("map.node_not_found", node_id, "Check node id"))?;
    target.pending_question_id = Some(question_id);
    target.status = NodeStatus::WaitingHitl;
    target.updated_by = DecisionActor::Runtime;
    map.revision += 1;
    map.updated_at_ms = now_ms;
    Ok(MapReceipt::from_map(map, vec![node_id.to_owned()]))
}

pub fn clear_worker_question(
    map: &mut KnowledgeMap,
    question_id: &str,
    answer_summary: Option<String>,
    now_ms: i64,
) -> Option<MapReceipt> {
    let pos = map
        .nodes
        .iter()
        .position(|n| n.pending_question_id.as_deref() == Some(question_id))?;
    let node_id = map.nodes[pos].id.clone();
    map.nodes[pos].pending_question_id = None;
    map.nodes[pos].updated_by = DecisionActor::Runtime;
    if map.nodes[pos].actor == NodeActor::Ai && map.nodes[pos].dispatch_id.is_some() {
        map.nodes[pos].status = NodeStatus::Running;
        map.nodes[pos].worker_state = Some(NodeWorkerState::Active);
    } else {
        map.nodes[pos].status = NodeStatus::Done;
        let gist = answer_summary.unwrap_or_else(|| "已在对话中完成拍板".to_owned());
        map.nodes[pos].resolution_summary = Some(gist.clone());
        let title = map.nodes[pos].title.clone();
        let refs = map.nodes[pos].artifact_refs.clone();
        let seq = map.nodes[pos].anchor_message_seq;
        upsert_decision_gist(map, &node_id, title, gist, refs, now_ms, seq);
    }
    recompute_readiness(map);
    map.revision += 1;
    map.updated_at_ms = now_ms;
    Some(MapReceipt::from_map(map, vec![node_id]))
}

/// D29：Worker 正常退出先标「待验收」，保持 `Running` 锁定下游，唤醒幕僚审阅后调接口标绿。
pub fn mark_worker_finished_pending_review(
    map: &mut KnowledgeMap,
    node_id: &str,
    now_ms: i64,
) -> Result<MapReceipt, MapError> {
    let target = map
        .nodes
        .iter_mut()
        .find(|n| n.id == node_id)
        .ok_or_else(|| MapError::new("map.node_not_found", node_id, "Check node id"))?;
    target.status = NodeStatus::Running;
    target.worker_state = Some(NodeWorkerState::FinishedPendingReview);
    target.failure_reason = None;
    target.updated_by = DecisionActor::Runtime;
    map.revision += 1;
    map.updated_at_ms = now_ms;
    Ok(MapReceipt::from_map(map, vec![node_id.to_owned()]))
}

/// 15 秒投递窗口之后卡片才确认进入运行：若节点仅因 `staff.worker_needs_attention` 标红，则自动恢复为 `Running`。
pub fn recover_unconfirmed_worker(
    map: &mut KnowledgeMap,
    node_id: &str,
    now_ms: i64,
) -> Option<MapReceipt> {
    let target = map.nodes.iter_mut().find(|n| n.id == node_id)?;
    if target.status != NodeStatus::Failed
        || target.failure_reason.as_deref() != Some("staff.worker_needs_attention")
    {
        return None;
    }
    target.status = NodeStatus::Running;
    target.worker_state = Some(NodeWorkerState::Active);
    target.failure_reason = None;
    target.updated_by = DecisionActor::Runtime;
    map.revision += 1;
    map.updated_at_ms = now_ms;
    Some(MapReceipt::from_map(map, vec![node_id.to_owned()]))
}

pub fn mark_worker_failed(
    map: &mut KnowledgeMap,
    node_id: &str,
    reason: String,
    now_ms: i64,
) -> Result<MapReceipt, MapError> {
    let target = map
        .nodes
        .iter_mut()
        .find(|n| n.id == node_id)
        .ok_or_else(|| MapError::new("map.node_not_found", node_id, "Check node id"))?;
    target.status = NodeStatus::Failed;
    target.worker_state = None;
    target.pending_question_id = None;
    target.failure_reason = Some(reason);
    target.updated_by = DecisionActor::Runtime;
    map.revision += 1;
    map.updated_at_ms = now_ms;
    Ok(MapReceipt::from_map(map, vec![node_id.to_owned()]))
}

/// 启动自愈：当本推进图不存在活跃 Worker 时，把意外残留的孤儿 `Running` 节点退回 `Pending` 并重算就绪态，
/// 避免 App 崩溃重启后因 `protects_wish_from_deletion` 锁死愿望删除。
pub fn reconcile_orphaned_running_nodes(map: &mut KnowledgeMap, now_ms: i64) -> Vec<String> {
    if let Some(host) = &map.host_schedule {
        use norma::protocol::HostStage;
        let Some(a) = host
            .attempt
            .as_ref()
            .filter(|a| host.version == 1 && a.stage != HostStage::Interrupted)
        else {
            return vec![];
        };
        let id = a.node_id.clone();
        if a.stage == HostStage::Review {
            if a.review_id.is_none() {
                return vec![];
            }
            let a = map
                .host_schedule
                .as_mut()
                .unwrap()
                .attempt
                .as_mut()
                .unwrap();
            a.review_id = None;
            a.reason = Some(super::hosted::REVIEW.into());
        } else {
            super::hosted::interrupt(
                map,
                super::hosted::INTERRUPTED,
                norma::protocol::HostControl::Paused,
            );
        }
        map.updated_at_ms = now_ms;
        map.revision += 1;
        return vec![id];
    }
    let mut recovered = Vec::new();
    for node in &mut map.nodes {
        if node.status == NodeStatus::Running {
            node.status = NodeStatus::Pending;
            node.worker_state = None;
            node.updated_by = DecisionActor::Runtime;
            recovered.push(node.id.clone());
        }
    }
    if !recovered.is_empty() {
        recompute_readiness(map);
        map.revision += 1;
        map.updated_at_ms = now_ms;
    }
    recovered
}

#[cfg(test)]
#[path = "../../tests/unit/knowledge_map_actionable_tests.rs"]
mod tests;
