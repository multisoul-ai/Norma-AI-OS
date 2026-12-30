//! 托管串行图。只在存储层锁内变更副本，提交后才能分发下一轮。
use super::{ops::upsert_decision_gist, MapError};
use norma::protocol::{
    DecisionActor, HostAttempt, HostControl as Control, HostReceipt, HostSchedule,
    HostStage as Stage, KnowledgeMap, MapNodeCategory, NodeActor, NodeStatus as Status,
    NodeWorkerState,
};
use sha2::{Digest, Sha256};

pub const STALE: &str = "map.stale_attempt";
pub const MANAGED: &str = "map.host_managed";
pub const INTERRUPTED: &str = "staff.map_worker.interrupted_on_restart";
pub const REVIEW: &str = "staff.map_worker.pending_check";
pub const LIMIT: &str = "staff.map_worker.quality_limit";
pub const STALLED: &str = "staff.map_worker.schedule_stalled";
pub const UNSUPPORTED: &str = "staff.map_worker.unsupported_host";
pub fn error(code: &str) -> MapError {
    MapError::new(code, "Invalid host transition", "Reload the map")
}

pub fn chain(map: &KnowledgeMap) -> Option<Vec<usize>> {
    if map.nodes.len() < 3 {
        return None;
    }
    let mut id = map.destination_id.as_str();
    let mut order = Vec::new();
    loop {
        let index = map.nodes.iter().position(|n| n.id == id)?;
        let n = &map.nodes[index];
        if order.contains(&index)
            || (!order.is_empty()
                && (n.actor != NodeActor::Ai
                    || matches!(
                        n.category,
                        MapNodeCategory::Fog | MapNodeCategory::Destination
                    )))
        {
            return None;
        }
        order.push(index);
        match n.blocked_by.as_slice() {
            [] => break,
            [parent] => id = parent,
            _ => return None,
        }
    }
    order.reverse();
    (order.len() == map.nodes.len()).then_some(order)
}

pub fn enroll(map: &mut KnowledgeMap) {
    if map.host_schedule.is_none()
        && map.revision == 1
        && !map.execution_approved
        && chain(map).is_some()
    {
        map.host_schedule = Some(HostSchedule {
            version: 1,
            checks: Vec::new(),
            control: Control::Unapproved,
            attempt: None,
            stalled: 0,
            receipts: Default::default(),
            pending_notice: None,
        });
    }
}

pub fn recompute(map: &mut KnowledgeMap) {
    let Some(indices) = chain(map) else { return };
    let mut resolved = true;
    let mut done = false;
    for i in indices {
        let n = &mut map.nodes[i];
        match n.status {
            Status::Done => {
                done |= n.category != MapNodeCategory::Destination;
                continue;
            }
            Status::Excluded => continue,
            Status::Pending | Status::Ready => {
                n.status = if resolved && (done || n.id != map.destination_id) {
                    Status::Ready
                } else {
                    Status::Pending
                }
            }
            _ => {}
        }
        resolved = false;
    }
    let ready = map
        .nodes
        .iter()
        .any(|n| n.id == map.destination_id && n.status == Status::Ready);
    if let Some(host) = &mut map.host_schedule {
        if host.attempt.is_none()
            && matches!(host.control, Control::Enabled | Control::AwaitingAcceptance)
        {
            host.control = if ready {
                Control::AwaitingAcceptance
            } else {
                Control::Enabled
            };
        }
    }
}

pub fn validate(map: &KnowledgeMap) -> Result<&HostSchedule, MapError> {
    map.host_schedule
        .as_ref()
        .filter(|s| s.version == 1 && chain(map).is_some())
        .ok_or_else(|| error(MANAGED))
}

pub fn frontier(map: &KnowledgeMap) -> Option<usize> {
    chain(map)?
        .into_iter()
        .find(|&i| !matches!(map.nodes[i].status, Status::Done | Status::Excluded))
}

pub fn editable(map: &KnowledgeMap, id: &str, restore: bool) -> Result<(), MapError> {
    if map.host_schedule.is_none() {
        return Ok(());
    }
    let host = validate(map)?;
    if matches!(host.control, Control::Cancelled | Control::Accepted)
        || host.attempt.is_some()
        || map.nodes.iter().any(|n| n.pending_question_id.is_some())
    {
        return Err(error(MANAGED));
    }
    let order = chain(map).ok_or_else(|| error(MANAGED))?;
    let pos = order
        .iter()
        .position(|&i| map.nodes[i].id == id)
        .ok_or_else(|| error(MANAGED))?;
    let n = &map.nodes[order[pos]];
    if n.category == MapNodeCategory::Destination
        || n.status == Status::Done
        || restore != (n.status == Status::Excluded)
        || (restore
            && order[pos + 1..]
                .iter()
                .any(|&i| map.nodes[i].status == Status::Done))
    {
        return Err(error(MANAGED));
    }
    Ok(())
}

pub fn rework(map: &mut KnowledgeMap, id: &str) -> Result<(), MapError> {
    if validate(map)?.control != Control::AwaitingAcceptance {
        return Err(error(MANAGED));
    }
    let order = chain(map).ok_or_else(|| error(MANAGED))?;
    let start = order
        .iter()
        .position(|&i| map.nodes[i].id == id && map.nodes[i].status == Status::Done)
        .ok_or_else(|| error(MANAGED))?;
    for &i in &order[start..] {
        let n = &mut map.nodes[i];
        if n.status == Status::Excluded {
            continue;
        }
        n.status = Status::Pending;
        n.resolution_summary = None;
        n.artifact_refs.clear();
        n.worker_state = None;
        map.decisions_so_far.retain(|g| g.node_id != n.id);
    }
    let host = map.host_schedule.as_mut().unwrap();
    host.control = Control::Enabled;
    host.pending_notice = None;
    recompute(map);
    Ok(())
}

fn token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub fn interrupt(map: &mut KnowledgeMap, reason: &str, control: Control) {
    let Some(host) = map.host_schedule.as_mut().filter(|s| s.version == 1) else {
        return;
    };
    if matches!(host.control, Control::Accepted | Control::Cancelled) {
        return;
    }
    host.control = control;
    if let Some(a) = &mut host.attempt {
        a.stage = Stage::Interrupted;
        a.review_id = None;
        a.reason = Some(reason.into());
        if let Some(n) = map.nodes.iter_mut().find(|n| n.id == a.node_id) {
            n.status = Status::Failed;
            n.failure_reason = Some(reason.into());
            n.worker_state = None;
        }
    }
    if control == Control::Cancelled {
        host.attempt = None;
    }
}

/// 仅在确认旧操作未产生未决副作用后允许恢复。复核只复用冻结的证据。
pub fn dispatch(
    map: &mut KnowledgeMap,
    run: &str,
    resume: bool,
    baseline: &str,
    now: i64,
) -> Result<(), MapError> {
    let host = validate(map)?;
    if !map.execution_approved
        || !map
            .worker_config
            .as_ref()
            .and_then(|c| c.grant.as_ref())
            .is_some_and(|g| !g.project_roots.is_empty())
        || !matches!(host.control, Control::Enabled | Control::Paused)
        || (host.control == Control::Paused && !resume)
        || map.nodes.iter().any(|n| n.pending_question_id.is_some())
    {
        return Err(error(MANAGED));
    }
    let index = frontier(map).ok_or_else(|| error(MANAGED))?;
    let node = &mut map.nodes[index];
    let host = map.host_schedule.as_mut().unwrap();
    if let Some(a) = &mut host.attempt {
        if a.node_id != node.id {
            return Err(error(STALE));
        }
        if matches!(a.stage, Stage::Review | Stage::Interrupted)
            && resume
            && a.snapshot != a.baseline
            && !a.snapshot.is_empty()
            && a.snapshot == baseline
            && !a.evidence.is_empty()
        {
            host.control = Control::Enabled;
            a.run_id = run.into();
            a.stage = Stage::Review;
            a.review_id = None;
            a.reason = None;
            node.status = Status::Running;
            node.worker_state = Some(NodeWorkerState::FinishedPendingReview);
            node.failure_reason = None;
            return Ok(());
        }
        if !resume || !matches!(a.stage, Stage::Interrupted | Stage::Review) {
            return Err(error(STALE));
        }
        if a.baseline != baseline && a.snapshot != baseline {
            return Err(error(INTERRUPTED));
        }
        record(host, "close", "interrupted", "", map.revision + 1);
        host.attempt = None;
    }
    if node.category == MapNodeCategory::Destination
        || !(node.status == Status::Ready
            || (resume && matches!(node.status, Status::Failed | Status::Running)))
    {
        return Err(error(MANAGED));
    }
    host.control = Control::Enabled;
    node.status = Status::Ready;
    node.worker_state = None;
    let reason = node.failure_reason.take();
    host.attempt = Some(HostAttempt {
        id: token(),
        node_id: node.id.clone(),
        run_id: run.into(),
        turn_id: token(),
        stage: Stage::Dispatching,
        created_at_ms: now,
        revision: map.revision + 1,
        review_id: None,
        reviews: 0,
        summary: String::new(),
        evidence: Vec::new(),
        baseline: baseline.into(),
        snapshot: String::new(),
        reason,
    });
    Ok(())
}

pub fn started(map: &mut KnowledgeMap) -> Result<(), MapError> {
    let a = map
        .host_schedule
        .as_mut()
        .and_then(|s| s.attempt.as_mut())
        .filter(|a| a.stage == Stage::Dispatching)
        .ok_or_else(|| error(STALE))?;
    a.stage = Stage::Running;
    let host = map.host_schedule.as_mut().unwrap();
    if let Some(receipt) = host.receipts.remove("pending-correction") {
        host.receipts
            .insert(format!("correction:{}", receipt.key), receipt);
    }
    let a = host.attempt.as_ref().unwrap();
    let node = map
        .nodes
        .iter_mut()
        .find(|n| n.id == a.node_id)
        .ok_or_else(|| error(STALE))?;
    super::delivery::acknowledge(&mut map.delivery, &node.id, &a.run_id);
    node.status = Status::Running;
    node.worker_state = Some(NodeWorkerState::Active);
    node.updated_by = DecisionActor::Runtime;
    Ok(())
}

pub use super::quality::quality_rounds;
pub fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}

fn record(host: &mut HostSchedule, kind: &str, decision: &str, body: &str, rev: u64) {
    let a = host.attempt.as_ref().unwrap();
    let key = match kind {
        "turn" => a.turn_id.clone(),
        "review" => a.review_id.clone().unwrap_or_default(),
        _ => a.id.clone(),
    };
    host.receipts.insert(
        format!("{kind}:{}", a.node_id),
        HostReceipt {
            attempt_id: a.id.clone(),
            key,
            fingerprint: digest(body),
            revision: rev,
            decision: decision.into(),
        },
    );
}

pub fn duplicate(
    map: &KnowledgeMap,
    kind: &str,
    node: &str,
    attempt: &str,
    key: &str,
    body: &str,
) -> Result<Option<HostReceipt>, MapError> {
    let host = validate(map)?;
    if let Some(receipt) = host
        .receipts
        .get(&format!("{kind}:{node}"))
        .filter(|r| r.attempt_id == attempt && r.key == key)
    {
        return if receipt.fingerprint == digest(body) {
            Ok(Some(receipt.clone()))
        } else {
            Err(error("map.result_conflict"))
        };
    }
    Ok(None)
}

pub fn submit(
    map: &mut KnowledgeMap,
    decision: &str,
    body: &str,
    summary: &str,
    evidence: Vec<String>,
    snapshot: String,
) -> Result<(), MapError> {
    if !matches!(decision, "submitted" | "continue" | "blocked") {
        return Err(error(STALE));
    }
    let host = map.host_schedule.as_mut().ok_or_else(|| error(MANAGED))?;
    let a = host
        .attempt
        .as_mut()
        .filter(|a| matches!(a.stage, Stage::Dispatching | Stage::Running))
        .ok_or_else(|| error(STALE))?;
    a.summary = summary.into();
    a.snapshot = snapshot;
    a.evidence = evidence;
    record(host, "turn", decision, body, map.revision + 1);
    if decision == "continue" || decision == "blocked" {
        if decision == "continue" && host.stalled < 2 {
            host.stalled += 1;
            let a = host.attempt.as_mut().unwrap();
            a.turn_id = token();
            a.stage = Stage::Dispatching;
            return Ok(());
        }
        interrupt(
            map,
            if decision == "blocked" {
                "staff.map_worker.host_blocked"
            } else {
                STALLED
            },
            Control::Enabled,
        );
        if decision == "blocked" {
            let host = map.host_schedule.as_mut().unwrap();
            record(host, "close", decision, body, map.revision + 1);
            host.attempt = None;
        }
        return Ok(());
    }
    let a = host.attempt.as_mut().unwrap();
    a.stage = Stage::Review;
    let n = map
        .nodes
        .iter_mut()
        .find(|n| n.id == a.node_id)
        .ok_or_else(|| error(STALE))?;
    n.status = Status::Running;
    n.worker_state = Some(NodeWorkerState::FinishedPendingReview);
    Ok(())
}

pub fn begin_review(map: &mut KnowledgeMap) -> Result<(), MapError> {
    let a = map
        .host_schedule
        .as_mut()
        .and_then(|s| s.attempt.as_mut())
        .filter(|a| a.stage == Stage::Review && a.review_id.is_none())
        .ok_or_else(|| error(STALE))?;
    a.reviews = a.reviews.saturating_add(1);
    a.review_id = Some(token());
    a.reason = None;
    Ok(())
}

pub fn decide(
    map: &mut KnowledgeMap,
    decision: &str,
    body: &str,
    now: i64,
) -> Result<(), MapError> {
    let host = map.host_schedule.as_mut().ok_or_else(|| error(MANAGED))?;
    let a = host
        .attempt
        .as_ref()
        .filter(|a| a.stage == Stage::Review && a.review_id.is_some())
        .ok_or_else(|| error(STALE))?;
    let node_id = a.node_id.clone();
    let summary = a.summary.clone();
    let refs = a.evidence.clone();
    record(host, "review", decision, body, map.revision + 1);
    if decision == "unavailable" || (decision == "pass" && refs.is_empty()) {
        let a = host.attempt.as_mut().unwrap();
        a.review_id = None;
        a.reason = Some(REVIEW.into());
        return Ok(());
    }
    if decision == "rework" && quality_rounds(host) + map.delivery.rounds.len() >= 2 {
        interrupt(map, LIMIT, Control::Enabled);
        return Ok(());
    }
    let n = map
        .nodes
        .iter_mut()
        .find(|n| n.id == node_id)
        .ok_or_else(|| error(STALE))?;
    record(host, "close", decision, body, map.revision + 1);
    host.attempt = None;
    n.worker_state = None;
    match decision {
        "pass" => {
            host.stalled = 0;
            n.status = Status::Done;
            n.updated_by = DecisionActor::Runtime;
            n.resolution_summary = Some(summary.clone());
            n.artifact_refs = refs.clone();
            let title = n.title.clone();
            let seq = n.anchor_message_seq;
            upsert_decision_gist(map, &node_id, title, summary, refs, now, seq);
        }
        "rework" => {
            let receipt = host.receipts[&format!("review:{node_id}")].clone();
            host.receipts.insert("pending-correction".into(), receipt);
            n.status = Status::Pending;
            n.failure_reason = serde_json::from_str::<serde_json::Value>(body)
                .ok()
                .and_then(|v| v["reason"].as_str().map(str::to_owned));
        }
        "blocked" => {
            n.status = Status::Failed;
            n.failure_reason = Some("staff.map_worker.host_blocked".into());
        }
        _ => return Err(error(STALE)),
    }
    recompute(map);
    if let Some(s) = map
        .host_schedule
        .as_mut()
        .filter(|h| h.control == Control::AwaitingAcceptance)
    {
        s.pending_notice = Some(map.revision + 1);
    }
    Ok(())
}
