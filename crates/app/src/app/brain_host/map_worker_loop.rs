//! 推进图唯一 ACP Worker 的专用后台线程循环：
//! 持有保活 `AcpSession`，消费信箱队列、处理显式打断、落盘 `.worker.json`/`.trace.jsonl` 与 10 分钟闲置退出。

use super::map_worker_runtime::{
    remove_if_matching, MapWorkerLaunchSpec, MapWorkerUiEvent, WorkerCommand,
};
use brain::acp::client::{AcpError, AcpSession, SessionOptions};
use brain::acp::trace::{TraceItem, TraceKind};
use brain::acp::worker_hosts::{PermissionHost, WorkerPermissionPolicy, WorkspaceQuestionHost};
use brain::lane::map_worker_prompt::{
    build_map_worker_followup_prompt, build_map_worker_initial_prompt, MapWorkerPromptInput,
};
use brain::session_store::now_ms;
use brain::staff::gate::map_worker_env;
use norma::protocol::{
    KnowledgeMap, MapNodeCategory, MapWorkerRun, MapWorkerStatus, MapWorkerTraceEntry,
    MapWorkerTraceKind, NodeStatus,
};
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
        queued_messages: 0,
    };
    persist_and_emit_run(&spec, &run);

    let mut session: Option<AcpSession> = None;
    let mut next_prompt = Some((
        build_map_worker_initial_prompt(&MapWorkerPromptInput {
            map: &spec.map,
            wish: spec.wish.as_ref(),
            projects: &spec.projects,
            norma_bin: &spec.norma_bin,
            focus_node_id: spec.focus_node_id.as_deref(),
            extra_instruction: spec.prompt_override.as_deref(),
            shared_repo_warning: shared_repo,
        }),
        spec.focus_node_id.clone(),
    ));

    loop {
        if shutdown.load(Ordering::Relaxed) {
            break;
        }
        let Some((prompt_text, focus_node)) = next_prompt.take() else {
            match inbox_rx.recv_timeout(WORKER_IDLE_TIMEOUT) {
                Ok(WorkerCommand::Prompt {
                    text,
                    focus_node_id,
                    ..
                }) => {
                    let rem = queued.fetch_sub(1, Ordering::Relaxed).saturating_sub(1);
                    run.queued_messages = rem;
                    let latest_map = spec
                        .store
                        .load_map(&ws_id, &map_id)
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| spec.map.clone());
                    let body = if session.is_some() {
                        build_map_worker_followup_prompt(
                            &latest_map,
                            &text,
                            focus_node_id.as_deref(),
                        )
                    } else {
                        build_map_worker_initial_prompt(&MapWorkerPromptInput {
                            map: &latest_map,
                            wish: spec.wish.as_ref(),
                            projects: &spec.projects,
                            norma_bin: &spec.norma_bin,
                            focus_node_id: focus_node_id.as_deref(),
                            extra_instruction: Some(&text),
                            shared_repo_warning: shared_repo,
                        })
                    };
                    next_prompt = Some((body, focus_node_id));
                    continue;
                }
                Ok(WorkerCommand::Shutdown)
                | Err(RecvTimeoutError::Timeout)
                | Err(RecvTimeoutError::Disconnected) => break,
            }
        };

        turn_cancel.store(false, Ordering::Relaxed);
        run.status = MapWorkerStatus::Running;
        run.active_focus_node_id = focus_node;
        run.last_error = None;
        run.last_activity_ms = now_ms();
        persist_and_emit_run(&spec, &run);

        if session.is_none() {
            match open_worker_session(&spec, &token, &turn_cancel) {
                Ok(opened) => {
                    session = Some(opened);
                    emit_trace(
                        &spec,
                        &mut trace_seq,
                        MapWorkerTraceKind::System,
                        format!("ACP Worker 已启动（{}）", spec.backend.kind.label()),
                        spec.model.clone().unwrap_or_default(),
                        None,
                    );
                }
                Err(err) => {
                    let msg = err.to_string();
                    run.status = MapWorkerStatus::Failed;
                    run.last_error = Some(msg.clone());
                    run.last_activity_ms = now_ms();
                    persist_and_emit_run(&spec, &run);
                    emit_trace(
                        &spec,
                        &mut trace_seq,
                        MapWorkerTraceKind::System,
                        "ACP Worker 启动失败".into(),
                        msg.clone(),
                        Some("failed".into()),
                    );
                    let _ = spec.ui_tx.try_send(MapWorkerUiEvent::TurnFinished {
                        ws_id: ws_id.clone(),
                        map_id: map_id.clone(),
                        run: run.clone(),
                        summary: String::new(),
                        error: Some(msg),
                        leftover_running_nodes: Vec::new(),
                    });
                    break;
                }
            }
        }

        let live = session.as_mut().expect("session initialized");
        let outcome = live.prompt_observed(
            &prompt_text,
            &[],
            &turn_cancel,
            None,
            &mut |item| {
                record_acp_trace(&spec, &mut trace_seq, &item);
            },
            &mut |_| {},
        );

        let preempted =
            drain_interrupt_command(&inbox_rx, &queued, &spec, &ws_id, &map_id, &mut run);
        match outcome {
            Ok(reply) => {
                if let Some(next) = preempted {
                    next_prompt = Some(next);
                    continue;
                }
                if shutdown.load(Ordering::Relaxed) {
                    break;
                }
                let latest_map = spec
                    .store
                    .load_map(&ws_id, &map_id)
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| spec.map.clone());
                let leftover = running_node_ids(&latest_map);
                run.status = classify_settled_status(&latest_map);
                run.last_summary = Some(truncate_summary(&reply));
                run.last_activity_ms = now_ms();
                persist_and_emit_run(&spec, &run);
                let _ = spec.ui_tx.try_send(MapWorkerUiEvent::TurnFinished {
                    ws_id: ws_id.clone(),
                    map_id: map_id.clone(),
                    run: run.clone(),
                    summary: reply,
                    error: None,
                    leftover_running_nodes: leftover,
                });
            }
            Err(AcpError::Cancelled) => {
                if shutdown.load(Ordering::Relaxed) {
                    break;
                }
                if let Some(next) = preempted {
                    next_prompt = Some(next);
                    continue;
                }
                let latest_map = spec
                    .store
                    .load_map(&ws_id, &map_id)
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| spec.map.clone());
                let leftover = running_node_ids(&latest_map);
                run.status = MapWorkerStatus::PausedHitl;
                run.last_activity_ms = now_ms();
                persist_and_emit_run(&spec, &run);
                let _ = spec.ui_tx.try_send(MapWorkerUiEvent::TurnFinished {
                    ws_id: ws_id.clone(),
                    map_id: map_id.clone(),
                    run: run.clone(),
                    summary: "用户已暂停本轮执行".into(),
                    error: None,
                    leftover_running_nodes: leftover,
                });
            }
            Err(err) => {
                if matches!(err, AcpError::Closed | AcpError::Timeout) {
                    session = None;
                }
                let msg = err.to_string();
                let latest_map = spec
                    .store
                    .load_map(&ws_id, &map_id)
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| spec.map.clone());
                let leftover = running_node_ids(&latest_map);
                run.status = MapWorkerStatus::Failed;
                run.last_error = Some(msg.clone());
                run.last_activity_ms = now_ms();
                persist_and_emit_run(&spec, &run);
                let _ = spec.ui_tx.try_send(MapWorkerUiEvent::TurnFinished {
                    ws_id: ws_id.clone(),
                    map_id: map_id.clone(),
                    run: run.clone(),
                    summary: String::new(),
                    error: Some(msg),
                    leftover_running_nodes: leftover,
                });
            }
        }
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
    let policy = WorkerPermissionPolicy {
        norma_bin: spec.norma_bin.clone(),
        project_roots: spec.project_roots.clone(),
        brain_state_root: Some(spec.state_dir.clone()),
    };
    let mut session = AcpSession::start_map_worker_cancellable(&options, policy, cancel)?;
    let perm_tx = spec.ui_tx.clone();
    let perm_ws = spec.ws_id.clone();
    session.set_permission_host(Some(PermissionHost::new(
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
    )));
    let q_tx = spec.ui_tx.clone();
    let q_ws = spec.ws_id.clone();
    session.set_workspace_question_host(Some(WorkspaceQuestionHost::new(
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
    )));
    Ok(session)
}

fn drain_interrupt_command(
    inbox_rx: &Receiver<WorkerCommand>,
    queued: &AtomicUsize,
    spec: &MapWorkerLaunchSpec,
    ws_id: &str,
    map_id: &str,
    run: &mut MapWorkerRun,
) -> Option<(String, Option<String>)> {
    let mut latest = None;
    while let Ok(cmd) = inbox_rx.try_recv() {
        match cmd {
            WorkerCommand::Prompt {
                text,
                focus_node_id,
                ..
            } => {
                let rem = queued.fetch_sub(1, Ordering::Relaxed).saturating_sub(1);
                run.queued_messages = rem;
                latest = Some((text, focus_node_id));
            }
            WorkerCommand::Shutdown => return None,
        }
    }
    let (text, focus) = latest?;
    let map = spec
        .store
        .load_map(ws_id, map_id)
        .ok()
        .flatten()
        .unwrap_or_else(|| spec.map.clone());
    Some((
        build_map_worker_followup_prompt(&map, &text, focus.as_deref()),
        focus,
    ))
}

fn persist_and_emit_run(spec: &MapWorkerLaunchSpec, run: &MapWorkerRun) {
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

fn running_node_ids(map: &KnowledgeMap) -> Vec<String> {
    map.nodes
        .iter()
        .filter(|n| n.status == NodeStatus::Running)
        .map(|n| n.id.clone())
        .collect()
}

fn classify_settled_status(map: &KnowledgeMap) -> MapWorkerStatus {
    let dest_done = map
        .nodes
        .iter()
        .any(|n| n.category == MapNodeCategory::Destination && n.status == NodeStatus::Done);
    if dest_done {
        MapWorkerStatus::Completed
    } else {
        MapWorkerStatus::PausedHitl
    }
}

fn truncate_summary(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= 360 {
        trimmed.to_owned()
    } else {
        let mut s: String = trimmed.chars().take(360).collect();
        s.push('…');
        s
    }
}
