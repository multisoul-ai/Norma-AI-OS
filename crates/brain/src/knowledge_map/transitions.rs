//! 知识地图节点状态推进与战争迷雾原子展开。

use super::ops::{
    build_node, dedup_ids, resolve_area_snapshot, rewrite_dependents, upsert_decision_gist,
};
use super::{recompute_readiness, validate_dag, MapError, MapReceipt, WorkspaceAreaCatalog};
use norma::protocol::{
    DecisionActor, ExpandFogPayload, KnowledgeMap, MapNodeCategory, NodeActor, NodeStatus,
    NodeWorkerState,
};
use std::collections::BTreeSet;

/// 原子拨开战争迷雾：替换为新清晰子节点（或空展开结案），并自动重写下游 `blocked_by`。
pub fn expand_fog(
    map: &mut KnowledgeMap,
    expected_revision: u64,
    fog_node_id: &str,
    payload: ExpandFogPayload,
    catalog: &WorkspaceAreaCatalog,
    now_ms: i64,
    anchor_seq: Option<u64>,
) -> Result<MapReceipt, MapError> {
    if map.host_schedule.is_some() {
        return Err(super::hosted::error(super::hosted::MANAGED));
    }
    if map.revision != expected_revision {
        return Err(MapError::conflict(expected_revision, map.revision));
    }
    let mut draft = map.clone();
    let fog_pos = draft
        .nodes
        .iter()
        .position(|n| n.id == fog_node_id)
        .ok_or_else(|| {
            MapError::new(
                "map.node_not_found",
                format!("fog node `{fog_node_id}` not found"),
                "Check fog node ids via `norma brain map get`",
            )
        })?;
    if draft.nodes[fog_pos].category != MapNodeCategory::Fog {
        return Err(MapError::new(
            "map.not_a_fog_node",
            format!("node `{fog_node_id}` is not a Fog node"),
            "Use `map patch` for non-fog nodes",
        ));
    }
    if matches!(
        draft.nodes[fog_pos].status,
        NodeStatus::Excluded | NodeStatus::Done
    ) {
        return Err(MapError::new(
            "staff.denied.map_exclude",
            format!("fog node `{fog_node_id}` is already closed or excluded"),
            "Create a new node instead of expanding a closed fog node",
        ));
    }
    let fog_prereqs = draft.nodes[fog_pos].blocked_by.clone();
    let fog_area = draft.nodes[fog_pos]
        .area_id
        .clone()
        .or_else(|| draft.area_id.clone());

    if payload.nodes.is_empty() {
        let summary = payload
            .resolution_summary
            .unwrap_or_else(|| "调研后确认无需额外拆分子任务".to_owned());
        let title = draft.nodes[fog_pos].title.clone();
        draft.nodes[fog_pos].status = NodeStatus::Done;
        draft.nodes[fog_pos].resolution_summary = Some(summary.clone());
        draft.nodes[fog_pos].anchor_message_seq = anchor_seq;
        draft.nodes[fog_pos].updated_by = DecisionActor::Staff;
        rewrite_dependents(&mut draft.nodes, fog_node_id, &fog_prereqs);
        upsert_decision_gist(
            &mut draft,
            fog_node_id,
            title,
            summary,
            Vec::new(),
            now_ms,
            anchor_seq,
        );
        validate_dag(&draft.nodes, &draft.destination_id)?;
        recompute_readiness(&mut draft);
        draft.revision += 1;
        draft.updated_at_ms = now_ms;
        *map = draft;
        return Ok(MapReceipt::from_map(map, vec![fog_node_id.to_owned()]));
    }

    let existing_ids: BTreeSet<String> = draft
        .nodes
        .iter()
        .filter(|n| n.id != fog_node_id)
        .map(|n| n.id.clone())
        .collect();
    let mut new_nodes = Vec::with_capacity(payload.nodes.len());
    let mut new_ids = BTreeSet::new();
    for mut input in payload.nodes {
        if input.category == MapNodeCategory::Destination {
            return Err(MapError::new(
                "map.missing_destination",
                "expand-fog cannot add another destination node",
                "Keep the existing unique destination node",
            ));
        }
        if existing_ids.contains(&input.id) || !new_ids.insert(input.id.clone()) {
            return Err(MapError::new(
                "map.duplicate_node_id",
                format!("expanded node id `{}` already exists", input.id),
                "Use fresh unique node ids when expanding fog",
            ));
        }
        if input.blocked_by.is_empty() {
            input.blocked_by = fog_prereqs.clone();
        }
        let raw_area = input.area_id.clone().or_else(|| fog_area.clone());
        let (area_id, snapshot) = resolve_area_snapshot(raw_area.as_deref(), catalog)?;
        new_nodes.push(build_node(input, area_id, snapshot, anchor_seq));
    }

    let exits = if payload.exit_node_ids.is_empty() {
        let referenced: BTreeSet<&str> = new_nodes
            .iter()
            .flat_map(|n| n.blocked_by.iter().map(String::as_str))
            .collect();
        new_nodes
            .iter()
            .filter(|n| !referenced.contains(n.id.as_str()))
            .map(|n| n.id.clone())
            .collect::<Vec<_>>()
    } else {
        for exit in &payload.exit_node_ids {
            if !new_ids.contains(exit) {
                return Err(MapError::new(
                    "map.dangling_dep",
                    format!("exit_node_id `{exit}` is not among expanded nodes"),
                    "Only list ids from the newly expanded nodes in exit_node_ids",
                ));
            }
        }
        dedup_ids(payload.exit_node_ids)
    };

    let changed: Vec<String> = new_nodes.iter().map(|n| n.id.clone()).collect();
    draft.nodes.remove(fog_pos);
    draft.nodes.extend(new_nodes);
    rewrite_dependents(&mut draft.nodes, fog_node_id, &exits);
    validate_dag(&draft.nodes, &draft.destination_id)?;
    recompute_readiness(&mut draft);
    draft.revision += 1;
    draft.updated_at_ms = now_ms;
    *map = draft;
    Ok(MapReceipt::from_map(map, changed))
}

pub struct NodeStatusUpdate {
    pub expected_revision: u64,
    pub node_id: String,
    pub status: NodeStatus,
    pub summary: Option<String>,
    pub artifact_refs: Vec<String>,
    pub reason: Option<String>,
    pub now_ms: i64,
    pub anchor_seq: Option<u64>,
}

/// 幕僚（Staff）推进自身可写节点的状态（不允许伪造 `Running`）。
pub fn set_node_status(
    map: &mut KnowledgeMap,
    update: NodeStatusUpdate,
) -> Result<MapReceipt, MapError> {
    set_node_status_inner(map, update, false)
}

/// 推进图唯一 ACP Worker 更新节点状态：允许并发将就绪/失败的 AI 节点标为 `Running` 并推进至 `Done`/`Failed`。
pub fn set_node_status_as_worker(
    map: &mut KnowledgeMap,
    update: NodeStatusUpdate,
) -> Result<MapReceipt, MapError> {
    set_node_status_inner(map, update, true)
}

fn set_node_status_inner(
    map: &mut KnowledgeMap,
    update: NodeStatusUpdate,
    allow_running: bool,
) -> Result<MapReceipt, MapError> {
    if map.host_schedule.is_some() {
        return Err(super::hosted::error(super::hosted::MANAGED));
    }
    let NodeStatusUpdate {
        expected_revision,
        node_id,
        status,
        summary,
        artifact_refs,
        reason,
        now_ms,
        anchor_seq,
    } = update;
    if map.revision != expected_revision {
        return Err(MapError::conflict(expected_revision, map.revision));
    }
    match status {
        NodeStatus::Running if !allow_running => {
            return Err(MapError::new(
                "staff.denied.map_forge_running",
                "AI cannot forge Running or WaitingHitl status directly",
                "Start the map ACP Worker instead",
            ));
        }
        NodeStatus::WaitingHitl => {
            return Err(MapError::new(
                "staff.denied.map_forge_running",
                "AI cannot forge Running or WaitingHitl status directly",
                "Ask the user via native question tool instead",
            ));
        }
        NodeStatus::Excluded => {
            return Err(MapError::new(
                "staff.denied.map_exclude",
                "AI cannot mark nodes Excluded",
                "Suggest excluding this node to the user in chat",
            ));
        }
        NodeStatus::Pending => {
            return Err(MapError::new(
                "staff.denied.map_invalid_status",
                "Pending status is derived automatically from dependencies",
                "Use ready, running, done, or failed",
            ));
        }
        NodeStatus::Ready | NodeStatus::Running | NodeStatus::Done | NodeStatus::Failed => {}
    }

    let mut draft = map.clone();
    let target = draft
        .nodes
        .iter_mut()
        .find(|n| n.id == node_id)
        .ok_or_else(|| {
            MapError::new(
                "map.node_not_found",
                format!("node `{node_id}` not found"),
                "Check node ids via `norma brain map get`",
            )
        })?;

    if target.actor == NodeActor::Me {
        return Err(MapError::new(
            "staff.denied.map_me_mutation",
            format!("AI cannot change status of Me node `{node_id}`"),
            "Only the user can complete personal Me nodes",
        ));
    }
    if target.actor == NodeActor::Hitl {
        return Err(MapError::new(
            "staff.denied.map_hitl_resolve",
            format!("AI cannot resolve HITL node `{node_id}` on behalf of the user"),
            "Ask the user to confirm or answer in chat",
        ));
    }
    if matches!(
        target.category,
        MapNodeCategory::Fog | MapNodeCategory::Destination
    ) {
        return Err(MapError::new(
            "staff.denied.map_invalid_status",
            format!(
                "cannot set status directly on {:?} node `{node_id}`",
                target.category
            ),
            "Use expand-fog for Fog nodes; Destination finishes automatically when prerequisites complete",
        ));
    }
    if target.status == NodeStatus::Excluded {
        return Err(MapError::new(
            "staff.denied.map_exclude",
            format!("AI cannot change status of excluded node `{node_id}`"),
            "Only the user can restore an excluded node",
        ));
    }
    if target.status == NodeStatus::WaitingHitl || target.pending_question_id.is_some() {
        return Err(MapError::new(
            "staff.denied.map_pending_question",
            format!("node `{node_id}` is waiting on a user answer to a Worker question"),
            "Wait for the user to answer the Worker question in chat",
        ));
    }
    if target.worker_state == Some(NodeWorkerState::Active) && !allow_running {
        return Err(MapError::new(
            "staff.denied.map_running_worker_override",
            format!("node `{node_id}` has an actively running Worker"),
            "Wait until the Worker finishes before marking it done or failed",
        ));
    }
    if status == NodeStatus::Running
        && !matches!(
            target.status,
            NodeStatus::Ready | NodeStatus::Running | NodeStatus::Failed
        )
    {
        return Err(MapError::new(
            "map.node_not_ready",
            format!(
                "node `{node_id}` has status {:?} and cannot enter Running before prerequisites finish",
                target.status
            ),
            "Finish prerequisite nodes before starting this node",
        ));
    }

    target.status = status;
    target.worker_state = None;
    target.updated_by = if allow_running {
        DecisionActor::Runtime
    } else {
        DecisionActor::Staff
    };
    if anchor_seq.is_some() {
        target.anchor_message_seq = anchor_seq;
    }
    if !artifact_refs.is_empty() {
        target.artifact_refs = artifact_refs;
    }
    match status {
        NodeStatus::Done => {
            target.failure_reason = None;
            let gist = summary
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("已完成「{}」", target.title));
            target.resolution_summary = Some(gist.clone());
            let title = target.title.clone();
            let refs = target.artifact_refs.clone();
            let seq = target.anchor_message_seq;
            upsert_decision_gist(&mut draft, &node_id, title, gist, refs, now_ms, seq);
        }
        NodeStatus::Failed => {
            target.failure_reason = reason.or(summary);
        }
        NodeStatus::Ready | NodeStatus::Running => {
            target.failure_reason = None;
        }
        _ => {}
    }

    recompute_readiness(&mut draft);
    draft.revision += 1;
    draft.updated_at_ms = now_ms;
    *map = draft;
    Ok(MapReceipt::from_map(map, vec![node_id]))
}
