//! 推进图唯一 ACP Worker 的专用后台线程循环：
//! 持有保活 `AcpSession`，消费信箱队列、处理显式打断、落盘 `.worker.json`/`.trace.jsonl` 与 10 分钟闲置退出。

#[path = "map_worker_settle.rs"]
mod settle;

use super::map_worker_runtime::{
    remove_if_matching, MapWorkerLaunchSpec, MapWorkerUiEvent, WorkerCommand,
};
use brain::acp::client::{AcpError, AcpSession, SessionOptions};
use brain::acp::trace::{TraceItem, TraceKind};
use brain::acp::worker_hosts::{PermissionHost, WorkerPermissionPolicy, WorkspaceQuestionHost};
use brain::acp::worker_scope::WorkerScope;
use brain::lane::map_worker_continuation::ERROR_MAP_LOAD;
use brain::lane::map_worker_continuation::{
    ContinuationTracker, MapProgressSnapshot, TurnOutcomeKind, PAUSE_REASON_USER,
};
use brain::lane::map_worker_prompt::{
    build_map_worker_followup_prompt, build_map_worker_initial_prompt, MapWorkerPromptInput,
};
use brain::session_store::now_ms;
use brain::staff::gate::map_worker_env;
use norma::protocol::{MapWorkerRun, MapWorkerStatus, MapWorkerTraceEntry, MapWorkerTraceKind};
use settle::{emit_autonomy_trace, flush_autonomy_traces, settle_turn, truncate_summary};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

const WORKER_IDLE_TIMEOUT: Duration = Duration::from_secs(600);

pub(super) struct WorkerThreadCtx {
    pub spec: MapWorkerLaunchSpec,
    pub run_id: String,
    pub token: String,
    pub inbox_rx: Receiver<WorkerCommand>,
    pub turn_cancel: Arc<AtomicBool>,
    pub shutdown: Arc<AtomicBool>,
    pub queued: Arc<AtomicUsize>,
    pub shared_repo: bool,
}

pub(super) fn run_worker_thread(ctx: WorkerThreadCtx) {
    let WorkerThreadCtx {
        mut spec,
        run_id,
        token,
        inbox_rx,
        turn_cancel,
        shutdown,
        queued,
        shared_repo,
    } = ctx;
    spec.norma_bin = super::config::shell_safe_bin(&spec.state_dir, spec.norma_bin);
    let ws_id = spec.ws_id.clone();
    let map_id = spec.map.id.clone();
    let started_at = now_ms();
    let trace_seq = std::cell::Cell::new(
        spec.store
            .read_worker_traces(&ws_id, &map_id, 1)
            .ok()
            .and_then(|v| v.last().map(|e| e.seq))
            .unwrap_or(0),
    );
    let mut run = MapWorkerRun {
        activity: None,
        attempt_id: None,
        run_id: run_id.clone(),
        map_id: map_id.clone(),
        status: MapWorkerStatus::Running,
        backend: spec.backend.kind.slug().to_owned(),
        model: spec.model.clone(),
        effort: spec.effort.clone(),
        active_focus_node_id: spec.focus_node_id.clone(),
        started_at_ms: started_at,
        last_activity_ms: started_at,
        last_summary: None,
        last_error: None,
        pause_reason: None,
        no_progress_continues: spec
            .store
            .load_worker_run(&ws_id, &map_id)
            .ok()
            .flatten()
            .map_or(0, |r| r.no_progress_continues),
        queued_messages: 0,
    };
    let declined = Arc::new(AtomicBool::new(false));
    let mut session: Option<AcpSession> = None;
    let mut continuation = ContinuationTracker {
        no_progress_continues: run.no_progress_continues,
        ..Default::default()
    };
    let mut next = Some((
        spec.prompt_override.clone().unwrap_or_default(),
        spec.focus_node_id.clone(),
    ));
    let mut first = true;
    let mut pending = std::collections::VecDeque::new();
    loop {
        // A sealed delivery has no more execution turns. Drop its ACP session
        // and token before a user can start a read-only delivery conversation.
        if run.status == MapWorkerStatus::Completed || shutdown.load(Ordering::Acquire) {
            break;
        }
        let incoming = if next.is_some() || !pending.is_empty() {
            inbox_rx.try_recv().ok()
        } else {
            match inbox_rx.recv_timeout(WORKER_IDLE_TIMEOUT) {
                Ok(cmd) => Some(cmd),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        };
        let tail = super::map_worker_runtime::drain_commands(&inbox_rx, &turn_cancel);
        let mut paused = false;
        for command in incoming.into_iter().chain(tail) {
            match command {
                WorkerCommand::Shutdown => break,
                WorkerCommand::Pause => {
                    paused = true;
                    queued.fetch_sub(pending.len(), Ordering::Relaxed);
                    pending.clear();
                    next = None;
                }
                WorkerCommand::Prompt {
                    resume,
                    text,
                    focus_node_id,
                } => {
                    paused = false;
                    pending.push_back((resume, text, focus_node_id));
                }
            }
        }
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        run.queued_messages = queued.load(Ordering::Relaxed);
        if paused {
            spec.autonomy.revoke();
            flush_autonomy_traces(&spec, &trace_seq);
            if spec.map.host_schedule.is_some() {
                schedule::stop(
                    &spec,
                    &run,
                    PAUSE_REASON_USER,
                    norma::protocol::HostControl::Paused,
                );
                session = None;
            }
            next = None;
            run.status = MapWorkerStatus::PausedHitl;
            run.pause_reason = Some(PAUSE_REASON_USER.into());
            persist_and_emit_run(&spec, &run);
            continue;
        }
        let mut resume = first;
        if let Some((explicit, text, focus)) = pending.pop_front() {
            run.queued_messages = queued.fetch_sub(1, Ordering::Relaxed) - 1;
            resume |= explicit;
            next = Some((text, focus));
        }
        let Some((text, focus)) = next.take() else {
            continue;
        };
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        if first && spec.map.host_schedule.is_some() && !session_api::fixture_allowed(&spec) {
            fail_turn(
                &spec,
                &trace_seq,
                &mut run,
                brain::knowledge_map::hosted::UNSUPPORTED.into(),
            );
            break;
        }
        if first && spec.project_roots.len() == 1 {
            let bound = WorkerScope::for_map(&spec.map).bind(&spec.project_roots[0]);
            if let Some(grant) = spec
                .map
                .worker_config
                .as_mut()
                .and_then(|cfg| cfg.grant.as_mut())
            {
                if grant.repository.is_none() {
                    grant.repository = bound.repository;
                }
            }
        }
        let current = if first {
            spec.store.install_worker_config(&ws_id, &spec.map)
        } else {
            spec.store.load_active_map(&ws_id, &map_id)
        };
        let Ok(map) = current else {
            fail_turn(&spec, &trace_seq, &mut run, ERROR_MAP_LOAD.into());
            break;
        };
        if first {
            spec.map = map.clone();
        }
        let Some(map) = delivery::prepare(&spec, &mut run, map, &turn_cancel, &queued, &mut next)
        else {
            continue;
        };
        first = false;
        if !map.execution_approved
            || map.worker_config != spec.map.worker_config
            || map.delivery.target != spec.map.delivery.target
        {
            spec.autonomy.revoke();
            flush_autonomy_traces(&spec, &trace_seq);
            run.status = MapWorkerStatus::PausedHitl;
            run.pause_reason =
                Some(brain::lane::map_worker_continuation::PAUSE_REASON_UNAPPROVED.into());
            persist_and_emit_run(&spec, &run);
            break;
        }
        if map
            .nodes
            .iter()
            .any(|n| n.id == map.destination_id && n.status == norma::protocol::NodeStatus::Done)
        {
            spec.autonomy.revoke();
            flush_autonomy_traces(&spec, &trace_seq);
            run.status = MapWorkerStatus::Completed;
            run.pause_reason = None;
            persist_and_emit_run(&spec, &run);
            break;
        }
        if map.host_schedule.is_some() {
            let mut hosted_seq = trace_seq.get();
            let mut driver = schedule::Driver {
                spec: &spec,
                run: &mut run,
                session: &mut session,
                seq: &mut hosted_seq,
                token: &token,
                cancel: &turn_cancel,
            };
            match driver.turn(map, &text, resume) {
                Ok(true) => next = Some((String::new(), None)),
                Ok(false) => {}
                Err(brain::knowledge_map::hosted::STALE) => {}
                Err(reason) => {
                    *driver.session = None;
                    if !turn_cancel.load(Ordering::Acquire) || reason == ERROR_MAP_LOAD {
                        driver.failed(reason);
                    } else {
                        schedule::stop(&spec, &run, reason, norma::protocol::HostControl::Paused);
                    }
                }
            }
            trace_seq.set(hosted_seq);
            continue;
        }
        if WorkerScope::allows_full_autonomy(&spec.map) {
            spec.autonomy.start_turn(&turn_cancel);
        }
        flush_autonomy_traces(&spec, &trace_seq);
        let before = MapProgressSnapshot::from_map(&map);
        let text = delivery::instructions(&map, text);
        let prompt = if session.is_some() {
            build_map_worker_followup_prompt(&map, &text, focus.as_deref())
        } else {
            build_map_worker_initial_prompt(&MapWorkerPromptInput {
                map: &map,
                wish: spec.wish.as_ref(),
                projects: &spec.projects,
                norma_bin: &spec.norma_bin,
                focus_node_id: focus.as_deref(),
                extra_instruction: Some(&text),
                shared_repo_warning: shared_repo,
            })
        };
        run.status = MapWorkerStatus::Running;
        run.activity = None;
        run.active_focus_node_id = focus;
        run.last_error = None;
        run.pause_reason = None;
        run.last_activity_ms = now_ms();
        persist_and_emit_run(&spec, &run);
        declined.store(false, Ordering::Relaxed);
        if session.is_none() {
            match open_worker_session(&spec, &token, &turn_cancel, declined.clone()) {
                Ok(opened) => session = Some(opened),
                Err(_) if shutdown.load(Ordering::Acquire) => break,
                Err(_) if turn_cancel.load(Ordering::Acquire) => continue,
                Err(err) => {
                    fail_turn(&spec, &trace_seq, &mut run, err.to_string());
                    break;
                }
            }
        }
        let live = session.as_mut().expect("opened above");
        let mut progress = schedule::Activity::default();
        let outcome = live.prompt_ticked(
            &prompt,
            &[],
            &turn_cancel,
            None,
            &mut |item| record_acp_trace(&spec, &trace_seq, &item),
            &mut |item| progress.update(&spec, &mut run, item),
        );
        flush_autonomy_traces(&spec, &trace_seq);
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let stopped = live.request_stop();
        if matches!(outcome, Err(AcpError::Closed | AcpError::Timeout)) {
            session = None;
        }
        if turn_cancel.load(Ordering::Acquire) {
            continue;
        }
        if let Some(reason) = stopped {
            fail_turn(&spec, &trace_seq, &mut run, reason.into());
            session = None;
            continue;
        }
        let (kind, reply) = match outcome {
            Ok(text) => (TurnOutcomeKind::Completed, text),
            Err(
                AcpError::Cancelled | AcpError::Transient(_) | AcpError::Closed | AcpError::Timeout,
            ) => (TurnOutcomeKind::RemoteCancelled, String::new()),
            Err(err) => {
                fail_turn(&spec, &trace_seq, &mut run, err.to_string());
                continue;
            }
        };
        let Ok(latest) = spec.store.load_active_map(&ws_id, &map_id) else {
            fail_turn(&spec, &trace_seq, &mut run, ERROR_MAP_LOAD.into());
            break;
        };
        let kind = if declined.load(Ordering::Relaxed) {
            TurnOutcomeKind::RequestDeclined
        } else {
            kind
        };
        if kind == TurnOutcomeKind::Completed
            && brain::lane::map_worker_continuation::ready_for_review(&latest)
        {
            delivery::finish(&spec, &mut run, &latest, &turn_cancel, &queued, &mut next);
            continue;
        }
        let outcome = continuation.decide_after_turn(&before, &latest, kind, &reply);
        run.no_progress_continues = continuation.no_progress_continues;
        if shutdown.load(Ordering::Acquire) || turn_cancel.load(Ordering::Acquire) {
            continue;
        }
        next = settle_turn(&spec, &trace_seq, &mut run, &latest, outcome, &reply);
    }
    spec.autonomy.revoke();
    flush_autonomy_traces(&spec, &trace_seq);
    if let Some(mut live) = session {
        live.terminate();
    }
    remove_if_matching(&ws_id, &map_id, &run_id);
    let _ = spec.ui_tx.try_send(MapWorkerUiEvent::Exited {
        ws_id,
        map_id,
        run_id,
    });
}

#[path = "map_delivery.rs"]
mod delivery;
#[path = "map_worker_session.rs"]
mod session_api;
use session_api::open_worker_session;
#[path = "map_worker_schedule.rs"]
mod schedule;

fn fail_turn(
    spec: &MapWorkerLaunchSpec,
    seq: &std::cell::Cell<u64>,
    run: &mut MapWorkerRun,
    error: String,
) {
    spec.autonomy.revoke();
    flush_autonomy_traces(spec, seq);
    run.status = MapWorkerStatus::Failed;
    run.pause_reason = None;
    run.last_error = Some(error.clone());
    run.last_activity_ms = now_ms();
    persist_and_emit_run(spec, run);
    let _ = spec.ui_tx.try_send(MapWorkerUiEvent::TurnFinished {
        ws_id: spec.ws_id.clone(),
        map_id: spec.map.id.clone(),
        run: run.clone(),
        summary: String::new(),
        error: Some(error),
        leftover_running_nodes: Vec::new(),
    });
}

fn persist_and_emit_run(spec: &MapWorkerLaunchSpec, run: &MapWorkerRun) {
    if matches!(
        spec.store.save_current_worker_run(&spec.ws_id, run, || {
            super::map_worker_runtime::active_run_id(&spec.ws_id, &spec.map.id).as_deref()
                == Some(&run.run_id)
        }),
        Ok(false)
    ) {
        return;
    }
    let _ = spec.ui_tx.try_send(MapWorkerUiEvent::RunUpdated {
        ws_id: spec.ws_id.clone(),
        run: run.clone(),
    });
}

fn emit_trace(
    spec: &MapWorkerLaunchSpec,
    seq: &mut u64,
    kind: MapWorkerTraceKind,
    title: String,
    detail: String,
    status: Option<String>,
) {
    *seq = seq.saturating_add(1);
    let entry = MapWorkerTraceEntry {
        seq: *seq,
        at_ms: now_ms(),
        kind,
        title,
        detail,
        status,
    };
    let _ = spec
        .store
        .append_worker_trace(&spec.ws_id, &spec.map.id, &entry);
    let _ = spec.ui_tx.try_send(MapWorkerUiEvent::TraceAppended {
        ws_id: spec.ws_id.clone(),
        map_id: spec.map.id.clone(),
        entry,
    });
}

pub(super) fn emit_trace_cell(
    spec: &MapWorkerLaunchSpec,
    seq: &std::cell::Cell<u64>,
    kind: MapWorkerTraceKind,
    title: String,
    detail: String,
    status: Option<String>,
) {
    let mut next_seq = seq.get();
    emit_trace(spec, &mut next_seq, kind, title, detail, status);
    seq.set(next_seq);
}

pub(super) fn record_acp_trace(
    spec: &MapWorkerLaunchSpec,
    seq: &std::cell::Cell<u64>,
    item: &TraceItem,
) {
    let emit_item = || {
        let kind = match item.kind {
            TraceKind::Thought => MapWorkerTraceKind::Thinking,
            TraceKind::ToolCall | TraceKind::ToolResult => MapWorkerTraceKind::Tool,
            TraceKind::Permission => MapWorkerTraceKind::Permission,
            TraceKind::Reply => MapWorkerTraceKind::Message,
            TraceKind::Turn => MapWorkerTraceKind::TurnEnd,
            TraceKind::Prompt
            | TraceKind::Plan
            | TraceKind::Error
            | TraceKind::Lifecycle
            | TraceKind::Unknown => MapWorkerTraceKind::System,
        };
        let status = item.tool.as_ref().and_then(|t| t.status.clone());
        emit_trace_cell(
            spec,
            seq,
            kind,
            item.title.clone(),
            truncate_summary(&item.text),
            status,
        );
    };
    if item.kind == TraceKind::Permission && item.title == "staff.map_worker.permission_pending" {
        emit_item();
        flush_autonomy_traces(spec, seq);
    } else if item.kind == TraceKind::Permission && item.title == "staff.map_worker.full_allowed" {
        while spec.autonomy.take_leading_enable() {
            emit_autonomy_trace(spec, seq, true);
        }
        emit_item();
        flush_autonomy_traces(spec, seq);
    } else {
        flush_autonomy_traces(spec, seq);
        emit_item();
    }
}
