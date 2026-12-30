//! One review transaction per delivery revision. User rework preserves the shared correction count.
use super::{hosted, recompute_readiness, MapError};
use crate::lane::map_worker_continuation::ready_for_review;
use norma::protocol::{
    Correction, Delivered, HostControl, KnowledgeMap, NodeActor, NodeStatus as Status, Requirement,
};

pub fn acknowledge(state: &mut norma::protocol::Delivery, node: &str, run: &str) {
    for change in state
        .changes
        .iter_mut()
        .filter(|c| c.node == node && c.received.is_none())
    {
        change.received = Some(run.into());
    }
}

fn stale() -> MapError {
    hosted::error(hosted::STALE)
}

pub fn request(
    map: &mut KnowledgeMap,
    id: &str,
    node: &str,
    text: &str,
    rework: bool,
) -> Result<(), MapError> {
    if let Some(old) = map.delivery.changes.iter().find(|r| r.id == id) {
        return if old.node == node && old.after == text {
            Ok(())
        } else {
            Err(stale())
        };
    }
    if text.trim().is_empty()
        || node == map.destination_id
        || map.delivery.retired.iter().any(|s| s == node)
    {
        return Err(stale());
    }
    let n = map
        .nodes
        .iter_mut()
        .find(|n| n.id == node && n.actor == NodeActor::Ai && n.status != Status::Excluded)
        .ok_or_else(stale)?;
    if rework {
        if n.status != Status::Done
            || (map.delivery.blocked.is_some() && !map.delivery.defects.iter().any(|id| id == node))
            || (map.delivery.blocked.is_none() && map.delivery.target.is_some())
            || map
                .delivery
                .rework_baseline()
                .is_none_or(|v| v.revision != map.revision)
        {
            return Err(stale());
        }
        map.delivery.target = Some(node.into());
        map.delivery.blocked = None;
        n.status = Status::Pending;
        n.resolution_summary = None;
        n.artifact_refs.clear();
        map.decisions_so_far.retain(|d| d.node_id != node);
        if let Some(host) = &mut map.host_schedule {
            host.control = HostControl::Enabled;
            host.pending_notice = None;
        }
    } else if n.status == Status::Done
        || map
            .delivery
            .target
            .as_deref()
            .is_some_and(|target| target != node)
    {
        return Err(stale());
    }
    map.revision += 1;
    let before = n.question_or_goal.clone();
    n.question_or_goal = if map.execution_approved {
        format!("{before}\n{text}")
    } else {
        text.into()
    };
    map.delivery.changes.push(Requirement {
        id: id.into(),
        node: node.into(),
        before,
        after: text.into(),
        revision: map.revision,
        received: None,
    });
    if rework {
        reset_end(map);
    }
    Ok(())
}

fn reset_end(map: &mut KnowledgeMap) {
    if let Some(end) = map.nodes.iter_mut().find(|n| n.id == map.destination_id) {
        end.status = Status::Pending;
        end.resolution_summary = None;
    }
    if map.host_schedule.is_some() {
        hosted::recompute(map)
    } else {
        recompute_readiness(map)
    }
}

pub fn review(
    map: &mut KnowledgeMap,
    revision: u64,
    defects: &[String],
    report: &str,
) -> Result<(), MapError> {
    if revision != map.revision
        || !ready_for_review(map)
        || report.trim().is_empty()
        || map.delivery.blocked.is_some()
        || map.delivery.changes.iter().any(|r| r.received.is_none())
        || map.nodes.iter().any(|n| {
            n.pending_proposal_id.is_some()
                || (n.status == Status::Done
                    && n.resolution_summary
                        .as_deref()
                        .is_none_or(|t| t.trim().is_empty())
                    && n.artifact_refs.is_empty())
        })
    {
        return Err(stale());
    }
    if defects.is_empty() {
        let end = map
            .nodes
            .iter_mut()
            .find(|n| n.id == map.destination_id)
            .ok_or_else(stale)?;
        end.status = Status::Done;
        end.resolution_summary = Some(report.into());
        if let Some(host) = &mut map.host_schedule {
            host.control = HostControl::Accepted;
            host.pending_notice = None;
        }
        map.delivery.versions.push(Delivered {
            revision: revision + 1,
            nodes: map.nodes.clone(),
            report: report.into(),
            rounds: map.delivery.rounds.clone(),
            files: Default::default(),
        });
        map.delivery.target = None;
        map.delivery.rejected = None;
        map.delivery.defects.clear();
        map.delivery.defect_reasons.clear();
    } else if map.delivery.rounds.len()
        + map.host_schedule.as_ref().map_or(0, hosted::quality_rounds)
        >= 2
        || defects.iter().any(|id| {
            map.delivery.target.as_ref().is_some_and(|t| t != id)
                || !map
                    .nodes
                    .iter()
                    .any(|n| n.id == *id && n.actor == NodeActor::Ai && n.status == Status::Done)
        })
    {
        reject(map, defects, report);
    } else {
        map.delivery.rounds.push(Correction {
            revision,
            nodes: defects.to_vec(),
            reason: report.into(),
        });
        for n in map.nodes.iter_mut().filter(|n| defects.contains(&n.id)) {
            n.status = Status::Pending;
            n.failure_reason = Some(report.into());
            n.resolution_summary = None;
            n.artifact_refs.clear();
        }
        map.decisions_so_far
            .retain(|d| !defects.contains(&d.node_id));
        reset_end(map);
    }
    map.revision += 1;
    Ok(())
}

/// Keep the exact verdict and checked outputs together, including on restart.
pub fn reject(map: &mut KnowledgeMap, defects: &[String], reason: &str) {
    map.delivery.blocked = Some(reason.into());
    map.delivery.defect_reasons.clear();
    map.delivery.defects = map
        .nodes
        .iter()
        .filter(|n| {
            n.id != map.destination_id
                && n.actor == NodeActor::Ai
                && n.status == Status::Done
                && defects.contains(&n.id)
        })
        .map(|n| n.id.clone())
        .collect();
    map.delivery.rejected = Some(Delivered {
        revision: map.revision + 1,
        nodes: map.nodes.clone(),
        files: Default::default(),
        report: reason.into(),
        rounds: map.delivery.rounds.clone(),
    });
}
