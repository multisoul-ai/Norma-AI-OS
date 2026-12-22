//! `map_worker_loop` 的回合结算与自动续推辅助模块。

use super::{emit_trace_cell, persist_and_emit_run, MapWorkerLaunchSpec, MapWorkerUiEvent};
use brain::lane::map_worker_continuation::TurnSettlement;
use brain::session_store::now_ms;
use norma::protocol::{
    KnowledgeMap, MapWorkerRun, MapWorkerStatus, MapWorkerTraceKind, NodeStatus,
};

pub(super) fn settle_turn(
    spec: &MapWorkerLaunchSpec,
    trace_seq: &std::cell::Cell<u64>,
    run: &mut MapWorkerRun,
    latest_map: &KnowledgeMap,
    settlement: TurnSettlement,
    reply: &str,
) -> Option<(String, Option<String>)> {
    let ws_id = spec.ws_id.clone();
    let map_id = spec.map.id.clone();
    let run_id = run.run_id.clone();
    match settlement {
        TurnSettlement::AutoContinue {
            prompt,
            actionable_node_ids,
            attempt,
            no_progress_attempts,
        } => {
            tracing::info!(
                %ws_id, %map_id, %run_id, attempt, no_progress_attempts,
                nodes = ?actionable_node_ids, "map worker auto-continuing"
            );
            emit_trace_cell(
                spec,
                trace_seq,
                MapWorkerTraceKind::System,
                "staff.map_worker.continuing".to_owned(),
                actionable_node_ids.join(", "),
                None,
            );
            Some((prompt, actionable_node_ids.first().cloned()))
        }
        TurnSettlement::Completed => {
            spec.autonomy.set_active(false);
            flush_autonomy_traces(spec, trace_seq);
            run.status = MapWorkerStatus::Completed;
            run.pause_reason = None;
            run.last_summary = Some(truncate_summary(reply));
            run.last_activity_ms = now_ms();
            tracing::info!(%ws_id, %map_id, %run_id, "map worker completed");
            persist_and_emit_run(spec, run);
            let _ = spec.ui_tx.try_send(MapWorkerUiEvent::TurnFinished {
                ws_id,
                map_id,
                run: run.clone(),
                summary: reply.to_owned(),
                error: None,
                leftover_running_nodes: running_node_ids(latest_map),
            });
            None
        }
        TurnSettlement::Paused {
            reason_code,
            detail,
        } => {
            spec.autonomy.set_active(false);
            flush_autonomy_traces(spec, trace_seq);
            let formatted = TurnSettlement::format_pause_reason(reason_code, detail.as_deref());
            run.status = MapWorkerStatus::PausedHitl;
            run.pause_reason = Some(formatted);
            run.last_error = None;
            if !reply.is_empty() {
                run.last_summary = Some(truncate_summary(reply));
            }
            run.last_activity_ms = now_ms();
            tracing::info!(%ws_id, %map_id, %run_id, reason = reason_code, "map worker paused");
            persist_and_emit_run(spec, run);
            let _ = spec.ui_tx.try_send(MapWorkerUiEvent::TurnFinished {
                ws_id,
                map_id,
                run: run.clone(),
                summary: reply.to_owned(),
                error: None,
                leftover_running_nodes: running_node_ids(latest_map),
            });
            None
        }
        TurnSettlement::Failed { reason_code } => {
            spec.autonomy.set_active(false);
            flush_autonomy_traces(spec, trace_seq);
            run.status = MapWorkerStatus::Failed;
            run.pause_reason = None;
            run.last_error = Some(reason_code.to_owned());
            run.last_activity_ms = now_ms();
            tracing::warn!(%ws_id, %map_id, %run_id, reason = reason_code, "map worker turn failed");
            persist_and_emit_run(spec, run);
            let _ = spec.ui_tx.try_send(MapWorkerUiEvent::TurnFinished {
                ws_id,
                map_id,
                run: run.clone(),
                summary: String::new(),
                error: Some(reason_code.to_owned()),
                leftover_running_nodes: running_node_ids(latest_map),
            });
            None
        }
    }
}

pub(super) fn emit_autonomy_trace(
    spec: &MapWorkerLaunchSpec,
    seq: &std::cell::Cell<u64>,
    enabled: bool,
) {
    emit_trace_cell(
        spec,
        seq,
        MapWorkerTraceKind::System,
        if enabled {
            "staff.map_worker.full_enabled"
        } else {
            "staff.map_worker.full_revoked"
        }
        .to_owned(),
        String::new(),
        None,
    );
}

pub(super) fn flush_autonomy_traces(spec: &MapWorkerLaunchSpec, seq: &std::cell::Cell<u64>) {
    for enabled in spec.autonomy.take_changes() {
        emit_autonomy_trace(spec, seq, enabled);
    }
}

pub(super) fn running_node_ids(map: &KnowledgeMap) -> Vec<String> {
    map.nodes
        .iter()
        .filter(|n| n.status == NodeStatus::Running)
        .map(|n| n.id.clone())
        .collect()
}

pub(super) fn truncate_summary(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= 360 {
        trimmed.to_owned()
    } else {
        let mut s: String = trimmed.chars().take(360).collect();
        s.push('…');
        s
    }
}
