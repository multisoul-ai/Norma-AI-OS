//! A user may change an unapproved plan, never its project grant or runtime state.
use super::{hosted, ops, recompute_readiness, validate_dag, MapError};
use norma::protocol::{
    DecisionActor, KnowledgeMap, MapNodeCategory as Category, MapNodeInput, NodeActor, NodeStatus,
};

#[derive(Clone)]
pub enum Edit {
    Save {
        id: Option<String>,
        title: String,
        goal: String,
        dependencies: Vec<String>,
        gate: bool,
    },
    Remove(String),
}

pub fn apply(map: &mut KnowledgeMap, edit: Edit) -> Result<(), MapError> {
    let stale = || hosted::error(hosted::STALE);
    if map.execution_approved
        || map.host_schedule.is_some()
        || !map.delivery.versions.is_empty()
        || map.nodes.iter().any(|n| {
            !matches!(n.status, NodeStatus::Ready | NodeStatus::Pending)
                || n.dispatch_id.is_some()
                || n.pending_question_id.is_some()
                || n.pending_proposal_id.is_some()
                || n.worker_state.is_some()
        })
    {
        return Err(stale());
    }
    let mut draft = map.clone();
    match edit {
        Edit::Remove(id) => {
            let index = draft
                .nodes
                .iter()
                .position(|n| {
                    n.id == id
                        && n.actor == NodeActor::Ai
                        && n.category != Category::Destination
                        && n.category != Category::Fog
                })
                .ok_or_else(stale)?;
            let removed = draft.nodes.remove(index);
            ops::rewrite_dependents(&mut draft.nodes, &id, &removed.blocked_by);
            draft.delivery.retired.push(id.clone());
            draft.delivery.changes.retain(|r| r.node != id);
        }
        Edit::Save {
            id,
            title,
            goal,
            dependencies,
            gate,
        } => {
            let title = title.trim().to_owned();
            let goal = goal.trim().to_owned();
            let blocked_by = ops::dedup_ids(dependencies);
            if title.is_empty() || goal.is_empty() || blocked_by.contains(&draft.destination_id) {
                return Err(stale());
            }
            if let Some(id) = id {
                let n = draft
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == id && n.category != Category::Fog)
                    .ok_or_else(stale)?;
                n.title = title;
                n.question_or_goal = goal.clone();
                n.updated_by = DecisionActor::User;
                n.blocked_by = blocked_by;
                if id == draft.destination_id {
                    draft.destination_summary = goal;
                }
            } else {
                let id = format!("step_{}", uuid::Uuid::new_v4().simple());
                let end = draft
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == draft.destination_id)
                    .ok_or_else(stale)?;
                end.blocked_by.push(id.clone());
                let mut node = ops::build_node(
                    MapNodeInput {
                        id,
                        title,
                        question_or_goal: goal,
                        blocked_by,
                        area_id: draft.area_id.clone(),
                        actor: if gate { NodeActor::Hitl } else { NodeActor::Ai },
                        category: if gate {
                            Category::Grilling
                        } else {
                            Category::Execution
                        },
                    },
                    draft.area_id.clone(),
                    end.project_name_snapshot.clone(),
                    None,
                );
                node.updated_by = DecisionActor::User;
                draft.nodes.push(node);
            }
        }
    }
    validate_dag(&draft.nodes, &draft.destination_id)?;
    // Include every leaf in final review, even after a predecessor is detached.
    let leaves: Vec<_> = draft
        .nodes
        .iter()
        .filter(|n| {
            n.id != draft.destination_id
                && !draft
                    .nodes
                    .iter()
                    .any(|other| other.blocked_by.contains(&n.id))
        })
        .map(|n| n.id.clone())
        .collect();
    draft
        .nodes
        .iter_mut()
        .find(|n| n.id == draft.destination_id)
        .ok_or_else(stale)?
        .blocked_by
        .extend(leaves);
    validate_dag(&draft.nodes, &draft.destination_id)?;
    recompute_readiness(&mut draft);
    draft.revision += 1;
    *map = draft;
    Ok(())
}
