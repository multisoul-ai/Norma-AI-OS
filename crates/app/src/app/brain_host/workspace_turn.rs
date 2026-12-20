//! 工作空间常驻幕僚单会话回合调度、流式回复与独立无权限后台摘要器。

use super::workspace_stream::{apply_stream_delta, trace_to_stream_delta, WorkspaceStreamDelta};
use super::*;
use brain::acp::client::{AcpSession, SessionOptions};
use brain::acp::staff_shell::StaffSandboxPolicy;
use brain::lane::summarizer::{
    run_incremental_summary, should_summarize, summarizer_session_options, DEFAULT_SUMMARY_STRIDE,
};
use brain::lane::workspace_prompt::{
    build_workspace_prompt, fresh_user_image_paths, load_fresh_images, WorkspacePromptInput,
};
use brain::session_store::{now_ms, segments};
use norma::protocol::{MessageIntent, ReplyStatus, ReplyTrigger, StaffReply, TaskMessage};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

impl MultisoulApp {
    /// 向当前桌面工作空间常驻幕僚单会话发送可见用户消息（支持思考中排队并保留意图/项目）。
    pub(crate) fn send_workspace_staff_message(
        &mut self,
        text: String,
        intent: Option<MessageIntent>,
        area_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let trimmed = text.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        if intent
            .as_ref()
            .is_some_and(|i| self.staff.ws.wish_unavailable(i.wish_id()))
        {
            self.staff.ws.wish_turn.next.clear();
            return;
        }
        if self.staff.ws.generating {
            self.staff
                .ws
                .pending_wake
                .push_user_request(trimmed, intent, area_id);
            cx.notify();
            return;
        }
        let target_wish = intent.as_ref().map(|intent| intent.wish_id().to_owned());
        let batch = self.staff.ws.wish_turn.begin(target_wish.as_deref());
        let (bg_ws, bg_text) = (ws_id.clone(), trimmed);
        let work = cx.background_executor().spawn(async move {
            store.append_message(&bg_ws, TaskMessage::User { text: bg_text }, intent, area_id)
        });
        cx.spawn(async move |app, cx| {
            let result = work.await;
            let _ = app.update(cx, |app, cx| {
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str()) {
                    return;
                }
                let Ok(record) = result else {
                    app.staff.ws.wish_turn.finish(&batch, false);
                    cx.notify();
                    return;
                };
                if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                    meta.last_message_seq = record.seq;
                }
                app.staff.ws.active_turn_wish_id = target_wish;
                app.staff.ws.messages.push(record);
                app.staff.ws.sync_list_count();
                app.start_workspace_staff_turn(ReplyTrigger::User, cx);
                app.staff
                    .ws
                    .wish_turn
                    .finish(&batch, app.staff.ws.generating);
                cx.notify();
            });
        })
        .detach();
    }

    /// 停止生成并把思考期间排队的用户输入退回输入框草稿继续编辑（保留后台 Event 唤醒）。
    pub(crate) fn stop_workspace_staff_turn(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.staff.ws.turn_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.staff.ws.generating = false;
        self.staff.ws.active_turn_wish_id = None;
        self.staff.ws.wish_turn.active.clear();
        self.staff.ws.active_turn_round = self.staff.ws.active_turn_round.saturating_add(1);
        let queued = self.staff.ws.pending_wake.drain_queued_inputs();
        if !queued.is_empty() {
            self.staff.drafts.insert(String::new(), queued.join("\n"));
        }
        if let Some(mut reply) = self.staff.ws.streaming_reply.take() {
            reply.finish(ReplyStatus::Stopped, 0);
            self.commit_workspace_reply(reply, cx);
        }
        self.staff.ws.sync_list_count();
        cx.notify();
    }

    /// 启动一轮工作空间常驻幕僚推理（后台探测后端、非阻塞沙盒初始化、单调路由与完整上下文）。
    pub(crate) fn start_workspace_staff_turn(
        &mut self,
        trigger: ReplyTrigger,
        cx: &mut Context<Self>,
    ) {
        if self.staff.ws.generating {
            self.staff.ws.pending_wake.record_wake(trigger);
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let Some(meta) = self.staff.ws.session_meta.clone() else {
            self.ensure_workspace_staff_loaded(cx);
            return;
        };
        let shared = owner::shared(cx);
        let Some(settings) = shared.settings() else {
            self.staff.error = Some(crate::app::staff::error_message(
                "island.staff_loading".to_owned(),
            ));
            cx.notify();
            return;
        };
        if !settings.enabled {
            self.staff.error = Some(crate::app::staff::error_message(
                "island.staff_disabled".to_owned(),
            ));
            cx.notify();
            return;
        }
        let Some(staff_token) = shared.mint_workspace_staff_token(&ws_id, &meta.session_id) else {
            self.staff.error = Some(crate::app::staff::error_message(
                "island.staff_loading".to_owned(),
            ));
            cx.notify();
            return;
        };
        let Ok(paths) = norma::orchestration::InstallPaths::for_current_process() else {
            shared.revoke_staff_token(&staff_token);
            return;
        };
        let Some(state_dir) = config::state_dir() else {
            shared.revoke_staff_token(&staff_token);
            return;
        };
        let project_roots: Vec<std::path::PathBuf> = self
            .desktop_workspace
            .areas
            .iter()
            .filter(|a| a.desktop_workspace_id == ws_id)
            .map(|a| a.root.clone())
            .collect();
        let projects = self.workspace_projects_summary(cx);
        let wishes = self.staff.ws.wishes.clone();
        let maps: Vec<_> = self.staff.ws.maps.values().cloned().collect();
        let focused_map_id = self.staff.ws.focused_map_id.clone();
        let recent_records = self.staff.ws.messages.clone();
        let fresh_after_seq = self
            .staff
            .ws
            .prompt_cursor
            .as_ref()
            .map_or(0, |c| c.last_seq);
        let fresh_image_paths = fresh_user_image_paths(&recent_records, fresh_after_seq);
        let round = self
            .staff
            .ws
            .active_turn_round
            .max(meta.round)
            .saturating_add(1);
        let cancel = Arc::new(AtomicBool::new(false));
        self.staff.ws.generating = true;
        self.staff.ws.active_turn_round = round;
        self.staff.ws.turn_cancel = Some(cancel.clone());
        self.staff.ws.streaming_reply = Some(StaffReply::new(round, trigger));
        self.staff.ws.sync_list_count();
        cx.notify();

        let started = Instant::now();
        let (bg_ws, bg_token, bg_cancel) = (ws_id.clone(), staff_token.clone(), cancel);
        let (stream_tx, stream_rx) = async_channel::unbounded::<WorkspaceStreamDelta>();
        let drain_rx = stream_rx.clone();
        let work = cx.background_executor().spawn(async move {
            // H11：后端探测、符号链接解析与沙盒建目录全部放在后台线程，零阻塞 GPUI 主线程。
            let backend = config::pick_backend(&settings)
                .ok_or_else(|| (false, "没有可用的 ACP 后端".to_owned()))?;
            let norma_bin = config::shell_safe_bin(&state_dir, paths.bundled_cli);
            let sandbox_dir = store
                .sandbox_dir(&bg_ws)
                .map_err(|e| (false, e.to_string()))?;
            // H6：每次新起 ACP 子进程均注入完整 Layer 1 + 长期摘要 + 实时状态 + 最近对话，避免 Turn 2+ 丢提示词。
            let (prompt_text, next_cursor) = build_workspace_prompt(
                &WorkspacePromptInput {
                    meta: &meta,
                    projects: &projects,
                    wishes: &wishes,
                    maps: &maps,
                    focused_map_id: focused_map_id.as_deref(),
                    recent_records: &recent_records,
                    norma_bin: &norma_bin,
                },
                None,
            );
            let models = settings.models_for(backend.kind);
            // H1：显式传递非空 route_id，使 `norma brain ...` CLI 进程环境完整通过本地校验。
            let route_id = format!("staff-ws:{bg_ws}");
            let base_env = config::adapter_env(&bg_token, &bg_ws, &route_id);
            let policy = StaffSandboxPolicy {
                norma_bin: norma_bin.clone(),
                sandbox_dir: sandbox_dir.clone(),
                project_roots: project_roots.clone(),
                brain_state_root: Some(state_dir),
                allow_write: true,
            };
            let options = SessionOptions {
                kind: backend.kind,
                program: backend.program.clone(),
                args: backend.args.clone(),
                cwd: sandbox_dir.clone(),
                env: brain::staff::gate::staff_env(&base_env, Some(&bg_token)),
                meta: brain::backend::session_meta_with_roots(
                    backend.kind,
                    models.main.as_deref(),
                    true,
                    Some(&project_roots),
                ),
                mode: brain::backend::session_mode(backend.kind).map(str::to_string),
                model: models.main.clone(),
                effort: brain::backend::effort_for(backend.kind, settings.strategy, true)
                    .map(str::to_string),
                handshake_timeout: Duration::from_secs(60),
                staff_shell: Some(norma_bin),
                staff_sandbox: Some(policy),
                deny_all_permissions: false,
            };
            let images = load_fresh_images(&fresh_image_paths);
            let map_err = |err: brain::acp::client::AcpError| {
                (
                    matches!(err, brain::acp::client::AcpError::Cancelled),
                    err.to_string(),
                )
            };
            let mut session =
                AcpSession::start_staff_cancellable(&options, &bg_cancel).map_err(map_err)?;
            let mut step_starts: std::collections::HashMap<String, Instant> =
                std::collections::HashMap::new();
            let text = session
                .prompt_observed(
                    &prompt_text,
                    &images,
                    &bg_cancel,
                    None,
                    &mut |_| {},
                    &mut |item| {
                        if let Some(delta) = trace_to_stream_delta(item, &mut step_starts) {
                            let _ = stream_tx.try_send(delta);
                        }
                    },
                )
                .map_err(map_err)?;
            drop(stream_tx);
            Ok::<_, (bool, String)>((text, next_cursor, backend, sandbox_dir, base_env))
        });

        let stream_ws = ws_id.clone();
        cx.spawn(async move |app, cx| {
            while let Ok(first) = stream_rx.recv().await {
                let mut batch = vec![first];
                while let Ok(more) = stream_rx.try_recv() {
                    batch.push(more);
                }
                let ok = app
                    .update(cx, |app, cx| {
                        if app.desktop_workspace.active_id.as_deref() != Some(stream_ws.as_str())
                            || app.staff.ws.active_turn_round != round
                        {
                            return false;
                        }
                        if let Some(reply) = app.staff.ws.streaming_reply.as_mut() {
                            for delta in batch {
                                apply_stream_delta(reply, delta);
                            }
                            app.staff.ws.remeasure_last_item();
                            cx.notify();
                            return true;
                        }
                        false
                    })
                    .unwrap_or(false);
                if !ok {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |app, cx| {
            let result = work.await;
            let _ = app.update(cx, |app, cx| {
                owner::shared(cx).revoke_staff_token(&staff_token);
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str())
                    || app.staff.ws.active_turn_round != round
                {
                    return;
                }
                app.staff.ws.generating = false;
                app.staff.ws.turn_cancel = None;
                app.staff.ws.active_turn_wish_id = None;
                app.staff.ws.wish_turn.active.clear();
                let mut reply = app
                    .staff
                    .ws
                    .streaming_reply
                    .take()
                    .unwrap_or_else(|| StaffReply::new(round, trigger));
                while let Ok(delta) = drain_rx.try_recv() {
                    apply_stream_delta(&mut reply, delta);
                }
                let elapsed = started.elapsed().as_millis() as u64;
                let mut summarizer_ctx = None;
                match result {
                    Ok((text, next_cursor, backend, sandbox_dir, base_env)) => {
                        if reply.text().trim().is_empty() && !text.trim().is_empty() {
                            reply.push_text(&text);
                        }
                        reply.finish(ReplyStatus::Done, elapsed);
                        app.staff.ws.prompt_cursor = Some(next_cursor);
                        if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                            meta.round = round;
                        }
                        summarizer_ctx = Some((backend, sandbox_dir, base_env));
                    }
                    Err((true, _)) => {
                        reply.finish(ReplyStatus::Stopped, elapsed);
                    }
                    Err((false, message)) => {
                        reply.finish(ReplyStatus::Failed, elapsed);
                        app.staff.error = Some(crate::app::staff::error_message(message));
                    }
                }
                app.commit_workspace_reply(reply, cx);
                if let Some((backend, sandbox_dir, base_env)) = summarizer_ctx {
                    app.maybe_spawn_workspace_summarizer(
                        ws_id.clone(),
                        backend,
                        sandbox_dir,
                        base_env,
                        cx,
                    );
                }
                let queued = app.staff.ws.pending_wake.drain_queued_requests();
                if let Some(first) = queued.first() {
                    let combined = queued
                        .iter()
                        .map(|q| q.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let intent = queued.iter().find_map(|q| q.intent.clone());
                    let area = first.area_id.clone();
                    app.staff.ws.wish_turn.next = queued
                        .iter()
                        .filter_map(|q| q.intent.as_ref().map(|i| i.wish_id().to_owned()))
                        .collect();
                    app.send_workspace_staff_message(combined, intent, area, cx);
                } else if let Some(next_trigger) = app.staff.ws.pending_wake.take_next(false) {
                    app.start_workspace_staff_turn(next_trigger, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 同步推入内存消息避免流式回复与落盘间隙闪烁，后台持久化后回填权威 `seq`。
    fn commit_workspace_reply(&mut self, reply: StaffReply, cx: &mut Context<Self>) {
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let optimistic_seq = self
            .staff
            .ws
            .messages
            .last()
            .map_or(0, |r| r.seq)
            .max(
                self.staff
                    .ws
                    .session_meta
                    .as_ref()
                    .map_or(0, |m| m.last_message_seq),
            )
            .saturating_add(1);
        let idx = self.staff.ws.messages.len();
        self.staff.ws.messages.push(segments::SessionMessageRecord {
            seq: optimistic_seq,
            at_ms: now_ms(),
            message: TaskMessage::Staff(reply.clone()),
            intent: None,
            area_id: None,
        });
        if let Some(meta) = self.staff.ws.session_meta.as_mut() {
            meta.last_message_seq = optimistic_seq;
        }
        self.staff.ws.sync_list_count();
        self.staff.ws.remeasure_last_item();
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let bg_ws = ws_id.clone();
        let work = cx.background_executor().spawn(async move {
            store.append_message(&bg_ws, TaskMessage::Staff(reply), None, None)
        });
        cx.spawn(async move |app, cx| {
            if let Ok(record) = work.await {
                let _ = app.update(cx, |app, cx| {
                    if app.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str()) {
                        if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                            meta.last_message_seq = meta.last_message_seq.max(record.seq);
                        }
                        if let Some(slot) = app.staff.ws.messages.get_mut(idx) {
                            slot.seq = record.seq;
                            slot.at_ms = record.at_ms;
                        }
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn maybe_spawn_workspace_summarizer(
        &mut self,
        ws_id: String,
        backend: brain::Backend,
        sandbox_dir: std::path::PathBuf,
        base_env: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        if self.staff.ws.summarizing {
            return;
        }
        let Some(meta) = self.staff.ws.session_meta.clone() else {
            return;
        };
        if !should_summarize(&meta, DEFAULT_SUMMARY_STRIDE) {
            return;
        }
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.staff.ws.summarizing = true;
        self.staff.ws.summary_cancel = Some(cancel.clone());
        let opts = summarizer_session_options(&backend, None, sandbox_dir, &base_env);
        let watermark = meta.summary_watermark_seq;
        let existing = meta.memory_summary.clone();
        let bg_ws = ws_id.clone();
        let work = cx.background_executor().spawn(async move {
            let dir = store.workspace_dir(&bg_ws);
            let delta = segments::read_after_seq(&dir, watermark).ok()?;
            let (summary, new_watermark) =
                run_incremental_summary(&opts, &existing, &delta, &cancel, Duration::from_secs(45))
                    .ok()??;
            let mut latest = store.load_or_init_session(&bg_ws).ok()?;
            latest.memory_summary = summary;
            latest.summary_watermark_seq = new_watermark;
            store.save_session(&latest).ok()?;
            Some(latest)
        });
        cx.spawn(async move |app, cx| {
            let updated = work.await;
            let _ = app.update(cx, |app, cx| {
                if app.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str()) {
                    app.staff.ws.summarizing = false;
                    app.staff.ws.summary_cancel = None;
                    if let Some(meta) = updated {
                        app.staff.ws.session_meta = Some(meta);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
