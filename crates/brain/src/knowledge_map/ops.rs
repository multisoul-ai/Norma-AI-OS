//! 供 AI 调用的原子知识地图写操作：建图、批处理修图、拨开迷雾、更新可写节点状态。

use super::{recompute_readiness, validate_dag, MapError, MapReceipt, WorkspaceAreaCatalog};
use norma::protocol::{
    ChartMapPayload, DecisionActor, KnowledgeMap, MapDecisionGist, MapNode, MapNodeCategory,
    MapNodeInput, MapPatchOp, NodeActor, NodeStatus, NodeWorkerState,
};
use std::collections::BTreeSet;

/// 为愿望首建知识地图：自动校验工作空间项目归属、唯一终点与无环拓扑。
pub fn create_map(
    map_id: impl Into<String>,
    wish_id: impl Into<String>,
    payload: ChartMapPayload,
    catalog: &WorkspaceAreaCatalog,
    now_ms: i64,
    anchor_seq: Option<u64>,
) -> Result<(KnowledgeMap, MapReceipt), MapError> {
    let (map_area_id, _) = resolve_area_snapshot(payload.area_id.as_deref(), catalog)?;
    let mut nodes = Vec::with_capacity(payload.nodes.len());
    let mut destination_id = String::new();
    for input in payload.nodes {
        let raw_area = input.area_id.clone().or_else(|| map_area_id.clone());
        let (area_id, snapshot) = resolve_area_snapshot(raw_area.as_deref(), catalog)?;
        if input.category == MapNodeCategory::Destination {
            destination_id = input.id.clone();
        }
        nodes.push(build_node(input, area_id, snapshot, anchor_seq));
    }
    validate_dag(&nodes, &destination_id)?;
    let changed: Vec<String> = nodes.iter().map(|n| n.id.clone()).collect();
    let mut map = KnowledgeMap {
        delivery: Default::default(),
        host_schedule: None,
        id: map_id.into(),
        wish_id: wish_id.into(),
        area_id: map_area_id,
        destination_id,
        destination_summary: payload.destination_summary,
        notes: payload.notes,
        revision: 1,
        nodes,
        decisions_so_far: Vec::new(),
        execution_approved: false,
        default_agent: None,
        worker_config: None,
        updated_at_ms: now_ms,
    };
    recompute_readiness(&mut map);
    let receipt = MapReceipt::from_map(&map, changed);
    Ok((map, receipt))
}

/// 带乐观锁的整批原子修图：任一条操作失败或破坏拓扑，整批回滚不修改原图。
pub fn apply_patch(
    map: &mut KnowledgeMap,
    expected_revision: u64,
    ops: Vec<MapPatchOp>,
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
    let mut changed = Vec::new();
    for op in ops {
        match op {
            MapPatchOp::SetDestination { summary, title } => {
                draft.destination_summary = summary;
                if let Some(title) = title {
                    if let Some(dest) = draft
                        .nodes
                        .iter_mut()
                        .find(|n| n.id == draft.destination_id)
                    {
                        dest.title = title;
                        changed.push(dest.id.clone());
                    }
                }
            }
            MapPatchOp::SetNotes { notes } => draft.notes = notes,
            MapPatchOp::UpsertNode { node } => {
                let raw_area = node.area_id.clone().or_else(|| draft.area_id.clone());
                let (area_id, snapshot) = resolve_area_snapshot(raw_area.as_deref(), catalog)?;
                let id = node.id.clone();
                if let Some(existing) = draft.nodes.iter_mut().find(|n| n.id == id) {
                    guard_ai_structure_edit(existing)?;
                    if existing.actor == NodeActor::Hitl && node.actor != NodeActor::Hitl {
                        return Err(MapError::new(
                            "staff.denied.map_hitl_resolve",
                            format!("AI cannot change actor of HITL node `{}`", existing.id),
                            "Keep HITL nodes owned by user decision",
                        ));
                    }
                    existing.title = node.title;
                    existing.question_or_goal = node.question_or_goal;
                    existing.category = node.category;
                    existing.actor = node.actor;
                    existing.area_id = area_id;
                    existing.project_name_snapshot = snapshot;
                    existing.blocked_by = dedup_ids(node.blocked_by);
                    existing.updated_by = DecisionActor::Staff;
                    if anchor_seq.is_some() {
                        existing.anchor_message_seq = anchor_seq;
                    }
                } else {
                    draft
                        .nodes
                        .push(build_node(node, area_id, snapshot, anchor_seq));
                }
                changed.push(id);
            }
            MapPatchOp::SetEdges {
                node_id,
                blocked_by,
            } => {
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
                guard_ai_structure_edit(target)?;
                target.blocked_by = dedup_ids(blocked_by);
                target.updated_by = DecisionActor::Staff;
                changed.push(node_id);
            }
            MapPatchOp::RemoveDraftNode { node_id } => {
                let pos = draft
                    .nodes
                    .iter()
                    .position(|n| n.id == node_id)
                    .ok_or_else(|| {
                        MapError::new(
                            "map.node_not_found",
                            format!("node `{node_id}` not found"),
                            "Check node ids via `norma brain map get`",
                        )
                    })?;
                let target = &draft.nodes[pos];
                guard_ai_structure_edit(target)?;
                if target.actor == NodeActor::Hitl {
                    return Err(MapError::new(
                        "staff.denied.map_hitl_resolve",
                        format!("AI cannot delete HITL node `{node_id}`"),
                        "Only the user can exclude or resolve a HITL node",
                    ));
                }
                if target.category == MapNodeCategory::Destination {
                    return Err(MapError::new(
                        "map.missing_destination",
                        "cannot remove destination node",
                        "Update the destination via set_destination instead",
                    ));
                }
                if target.dispatch_id.is_some()
                    || target.pending_proposal_id.is_some()
                    || target.pending_question_id.is_some()
                {
                    return Err(MapError::new(
                        "staff.denied.map_running_worker_override",
                        format!("node `{node_id}` has bound runtime state and cannot be deleted"),
                        "Ask the user to exclude or stop the bound worker instead",
                    ));
                }
                let inherited = target.blocked_by.clone();
                draft.nodes.remove(pos);
                rewrite_dependents(&mut draft.nodes, &node_id, &inherited);
                changed.push(node_id);
            }
            MapPatchOp::UpdateSummary {
                node_id,
                summary,
                artifact_refs,
            } => {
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
                        format!("AI cannot modify personal Me node `{node_id}`"),
                        "Leave personal Me nodes for the user to edit",
                    ));
                }
                target.resolution_summary = Some(summary.clone());
                if !artifact_refs.is_empty() {
                    target.artifact_refs = artifact_refs.clone();
                }
                if target.status == NodeStatus::Done {
                    let title = target.title.clone();
                    let refs = target.artifact_refs.clone();
                    let seq = target.anchor_message_seq.or(anchor_seq);
                    upsert_decision_gist(&mut draft, &node_id, title, summary, refs, now_ms, seq);
                }
                changed.push(node_id);
            }
        }
    }
    validate_dag(&draft.nodes, &draft.destination_id)?;
    recompute_readiness(&mut draft);
    draft.revision += 1;
    draft.updated_at_ms = now_ms;
    *map = draft;
    Ok(MapReceipt::from_map(map, dedup_ids(changed)))
}

pub(super) fn upsert_decision_gist(
    map: &mut KnowledgeMap,
    node_id: &str,
    title: String,
    summary: String,
    artifact_refs: Vec<String>,
    resolved_at_ms: i64,
    anchor_message_seq: Option<u64>,
) {
    let entry = MapDecisionGist {
        node_id: node_id.to_owned(),
        title,
        summary,
        artifact_refs,
        resolved_at_ms,
        anchor_message_seq,
    };
    if let Some(existing) = map
        .decisions_so_far
        .iter_mut()
        .find(|item| item.node_id == node_id)
    {
        *existing = entry;
    } else {
        map.decisions_so_far.push(entry);
    }
}

pub(super) fn rewrite_dependents(nodes: &mut [MapNode], removed_id: &str, replacements: &[String]) {
    for node in nodes {
        if !node.blocked_by.iter().any(|dep| dep == removed_id) {
            continue;
        }
        let mut next = Vec::with_capacity(node.blocked_by.len() + replacements.len());
        for dep in &node.blocked_by {
            if dep == removed_id {
                for rep in replacements {
                    if rep != &node.id && !next.contains(rep) {
                        next.push(rep.clone());
                    }
                }
            } else if !next.contains(dep) {
                next.push(dep.clone());
            }
        }
        node.blocked_by = next;
    }
}

fn guard_ai_structure_edit(existing: &MapNode) -> Result<(), MapError> {
    if existing.actor == NodeActor::Me {
        return Err(MapError::new(
            "staff.denied.map_me_mutation",
            format!("AI cannot modify personal Me node `{}`", existing.id),
            "Leave personal Me nodes under user control",
        ));
    }
    if existing.status == NodeStatus::Excluded {
        return Err(MapError::new(
            "staff.denied.map_exclude",
            format!("AI cannot modify user-excluded node `{}`", existing.id),
            "Excluded nodes can only be restored by the user",
        ));
    }
    if existing.status == NodeStatus::Done {
        return Err(MapError::new(
            "staff.denied.map_immutable_node",
            format!("AI cannot modify completed node `{}`", existing.id),
            "Add a follow-up node instead of modifying a completed node",
        ));
    }
    if existing.status == NodeStatus::WaitingHitl || existing.pending_question_id.is_some() {
        return Err(MapError::new(
            "staff.denied.map_pending_question",
            format!(
                "AI cannot modify node `{}` while waiting for user input",
                existing.id
            ),
            "Wait for the user to answer in chat first",
        ));
    }
    if existing.worker_state == Some(NodeWorkerState::Active) {
        return Err(MapError::new(
            "staff.denied.map_running_worker_override",
            format!("node `{}` has an active Worker running", existing.id),
            "Wait until the running Worker completes",
        ));
    }
    Ok(())
}

pub(super) fn resolve_area_snapshot(
    area_id: Option<&str>,
    catalog: &WorkspaceAreaCatalog,
) -> Result<(Option<String>, Option<String>), MapError> {
    match area_id {
        None => Ok((None, None)),
        Some(raw) => match catalog.resolve(raw) {
            Some((id, name)) => Ok((Some(id), Some(name))),
            None => Err(MapError::new(
                "map.invalid_area_id",
                format!("project area `{raw}` does not belong to this workspace"),
                format!("Use one of: {:?}", catalog.valid_ids()),
            )),
        },
    }
}

pub(super) fn build_node(
    input: MapNodeInput,
    area_id: Option<String>,
    project_name_snapshot: Option<String>,
    anchor_message_seq: Option<u64>,
) -> MapNode {
    MapNode {
        id: input.id,
        title: input.title,
        question_or_goal: input.question_or_goal,
        category: input.category,
        actor: input.actor,
        status: NodeStatus::Pending,
        area_id,
        project_name_snapshot,
        blocked_by: dedup_ids(input.blocked_by),
        pending_proposal_id: None,
        dispatch_id: None,
        card_ref: None,
        worker_state: None,
        pending_question_id: None,
        failure_reason: None,
        resolution_summary: None,
        artifact_refs: Vec::new(),
        exclusion_reason: None,
        anchor_message_seq,
        updated_by: DecisionActor::Staff,
    }
}

pub(super) fn dedup_ids(ids: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if seen.insert(id.clone()) {
            out.push(id);
        }
    }
    out
}
