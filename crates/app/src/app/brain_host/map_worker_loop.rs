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
use settle::{settle_turn, truncate_summary};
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
    let mut trace_seq = spec
        .store
        .read_worker_traces(&ws_id, &map_id, 1)
        .ok()
        .and_then(|v| v.last().map(|e| e.seq))
        .unwrap_or(0);
    let mut run = MapWorkerRun {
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
    loop {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let incoming = if next.is_some() {
            inbox_rx.try_recv().ok()
        } else {
            match inbox_rx.recv_timeout(WORKER_IDLE_TIMEOUT) {
                Ok(cmd) => Some(cmd),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        };
        let tail = super::map_worker_runtime::drain_commands(&inbox_rx, &turn_cancel);
        // 暂停是信箱中的屏障，丢弃此前排队的指令；后续显式指令保留顺序。
        let mut messages = Vec::new();
        let mut paused = false;
        let mut focus = None;
        for command in incoming.into_iter().chain(tail) {
            match command {
                WorkerCommand::Shutdown => break,
                WorkerCommand::Pause => {
                    paused = true;
                    messages.clear();
                    focus = None;
                }
                WorkerCommand::Prompt {
                    text,
                    focus_node_id,
                } => {
                    queued.fetch_sub(1, Ordering::Relaxed);
                    paused = false;
                    messages.push(text);
                    if focus_node_id.is_some() {
                        focus = focus_node_id;
                    }
                }
            }
        }
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        run.queued_messages = queued.load(Ordering::Relaxed);
        if paused {
            next = None;
            run.status = MapWorkerStatus::PausedHitl;
            run.pause_reason = Some(PAUSE_REASON_USER.into());
            persist_and_emit_run(&spec, &run);
            continue;
        }
        if !messages.is_empty() {
            if first {
                if let Some((original, _)) = next.take() {
                    messages.insert(0, original);
                }
            }
            next = Some((messages.join("\n"), focus));
        }
        let Some((text, focus)) = next.take() else {
            continue;
        };
        if shutdown.load(Ordering::Acquire) {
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
            fail_turn(&spec, &mut run, ERROR_MAP_LOAD.into());
            break;
        };
        if first {
            spec.map = map.clone();
        }
        first = false;
        if !map.execution_approved || map.worker_config != spec.map.worker_config {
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
            run.status = MapWorkerStatus::Completed;
            run.pause_reason = None;
            persist_and_emit_run(&spec, &run);
            break;
        }
        let before = MapProgressSnapshot::from_map(&map);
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
                    fail_turn(&spec, &mut run, err.to_string());
                    break;
                }
            }
        }
        let live = session.as_mut().expect("opened above");
        let outcome = live.prompt_observed(
            &prompt,
            &[],
            &turn_cancel,
            None,
            &mut |item| record_acp_trace(&spec, &mut trace_seq, &item),
            &mut |_| {},
        );
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        if matches!(outcome, Err(AcpError::Closed | AcpError::Timeout)) {
            session = None;
        }
        if turn_cancel.load(Ordering::Acquire) || queued.load(Ordering::Acquire) > 0 {
            continue;
        }
        let (kind, reply) = match outcome {
            Ok(text) => (TurnOutcomeKind::Completed, text),
            Err(
                AcpError::Cancelled | AcpError::Transient(_) | AcpError::Closed | AcpError::Timeout,
            ) => (TurnOutcomeKind::RemoteCancelled, String::new()),
            Err(err) => {
                fail_turn(&spec, &mut run, err.to_string());
                continue;
            }
        };
        let Ok(latest) = spec.store.load_active_map(&ws_id, &map_id) else {
            fail_turn(&spec, &mut run, ERROR_MAP_LOAD.into());
            break;
        };
        let kind = if declined.load(Ordering::Relaxed) {
            TurnOutcomeKind::RequestDeclined
        } else {
            kind
        };
        let outcome = continuation.decide_after_turn(&before, &latest, kind, &reply);
        run.no_progress_continues = continuation.no_progress_continues;
        if shutdown.load(Ordering::Acquire)
            || turn_cancel.load(Ordering::Acquire)
            || queued.load(Ordering::Acquire) > 0
        {
            continue;
        }
        next = settle_turn(&spec, &mut trace_seq, &mut run, &latest, outcome, &reply);
    }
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

fn open_worker_session(
    spec: &MapWorkerLaunchSpec,
    token: &str,
    cancel: &AtomicBool,
    declined: Arc<AtomicBool>,
) -> Result<AcpSession, AcpError> {
    let cwd = spec
        .project_roots
        .first()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let route_id = format!("map-worker:{}:{}", spec.ws_id, spec.map.id);
    let base_env = super::config::adapter_env("", &spec.ws_id, &route_id);
    let options = SessionOptions {
        kind: spec.backend.kind,
        program: spec.backend.program.clone(),
        args: spec.backend.args.clone(),
        cwd,
        env: map_worker_env(&base_env, token, &spec.ws_id),
        meta: brain::backend::map_worker_session_meta(
            spec.backend.kind,
            spec.model.as_deref(),
            &spec.project_roots,
        ),
        mode: brain::backend::session_mode(spec.backend.kind).map(str::to_owned),
        model: spec.model.clone(),
        effort: spec.effort.clone(),
        effort_config_id: None,
        strict_model: spec.model.is_some(),
        strict_effort: spec.effort.is_some(),
        handshake_timeout: Duration::from_secs(60),
        staff_shell: None,
        staff_sandbox: None,
        deny_all_permissions: false,
    };
    let scope = WorkerScope::for_map(&spec.map);
    let policy = WorkerPermissionPolicy {
        scope,
        norma_bin: spec.norma_bin.clone(),
        project_roots: spec.project_roots.clone(),
        brain_state_root: Some(spec.state_dir.clone()),
    };
    let mut session = AcpSession::start_map_worker_cancellable(&options, policy, cancel)?;
    let store = spec.store.clone();
    let (ws, map) = (spec.ws_id.clone(), spec.map.id.clone());
    let tx = spec.ui_tx.clone();
    let ws_id = spec.ws_id.clone();
    let on_close: brain::acp::worker_hosts::WorkerRequestClosed = Arc::new(move |id, accepted| {
        if !accepted {
            declined.store(true, Ordering::Relaxed);
        }
        let _ = tx.try_send(MapWorkerUiEvent::RequestClosed {
            ws_id: ws_id.clone(),
            id,
        });
    });
    let perm_tx = spec.ui_tx.clone();
    let perm_ws = spec.ws_id.clone();
    session.set_permission_host(Some(
        PermissionHost::new(
            spec.map.id.clone(),
            Arc::new(move |request| {
                let (reply_tx, reply_rx) = mpsc::channel();
                let _ = perm_tx.try_send(MapWorkerUiEvent::PermissionRequested {
                    ws_id: perm_ws.clone(),
                    request,
                    reply_tx,
                });
                reply_rx
            }),
        )
        .on_close(on_close.clone())
        .with_reservation(Arc::new(move |key| {
            store.claim_worker_effect(&ws, &map, key).unwrap_or(false)
        })),
    ));
    let q_tx = spec.ui_tx.clone();
    let q_ws = spec.ws_id.clone();
    session.set_workspace_question_host(Some(
        WorkspaceQuestionHost::new(
            spec.map.id.clone(),
            Arc::new(move |request| {
                let (reply_tx, reply_rx) = mpsc::channel();
                let _ = q_tx.try_send(MapWorkerUiEvent::QuestionRequested {
                    ws_id: q_ws.clone(),
                    request,
                    reply_tx,
                });
                reply_rx
            }),
        )
        .on_close(on_close),
    ));
    Ok(session)
}

fn fail_turn(spec: &MapWorkerLaunchSpec, run: &mut MapWorkerRun, error: String) {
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
    if super::map_worker_runtime::active_run_id(&spec.ws_id, &spec.map.id).as_deref()
        != Some(&run.run_id)
    {
        return;
    }
    let _ = spec.store.save_worker_run(&spec.ws_id, run);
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

fn record_acp_trace(spec: &MapWorkerLaunchSpec, seq: &mut u64, item: &TraceItem) {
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
    emit_trace(
        spec,
        seq,
        kind,
        item.title.clone(),
        truncate_summary(&item.text),
        status,
    );
}
