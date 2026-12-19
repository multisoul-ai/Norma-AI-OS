//! 工作空间常驻幕僚单会话回合调度、流式回复与独立无权限后台摘要器。

use super::*;
use brain::acp::client::{AcpSession, SessionOptions};
use brain::acp::staff_shell::StaffSandboxPolicy;
use brain::acp::trace::TraceKind;
use brain::lane::summarizer::{
    run_incremental_summary, should_summarize, summarizer_session_options, DEFAULT_SUMMARY_STRIDE,
};
use brain::lane::workspace_prompt::{
    build_workspace_prompt, fresh_user_image_paths, load_fresh_images, WorkspacePromptInput,
};
use brain::session_store::segments;
use norma::protocol::{MessageIntent, ReplyStatus, ReplyTrigger, StaffReply, TaskMessage};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

impl MultisoulApp {
    /// 向当前桌面工作空间常驻幕僚单会话发送可见用户消息（支持思考中排队继续输入）。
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
        if self.staff.ws.generating {
            self.staff.ws.pending_wake.push_user_input(trimmed);
            cx.notify();
            return;
        }
        let (bg_ws, bg_text) = (ws_id.clone(), trimmed);
        let work = cx.background_executor().spawn(async move {
            store.append_message(&bg_ws, TaskMessage::User { text: bg_text }, intent, area_id)
        });
        cx.spawn(async move |app, cx| {
            if let Ok(record) = work.await {
                let _ = app.update(cx, |app, cx| {
                    if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str()) {
                        return;
                    }
                    if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                        meta.last_message_seq = record.seq;
                    }
                    app.staff.ws.messages.push(record);
                    app.staff.ws.sync_list_count();
                    app.start_workspace_staff_turn(ReplyTrigger::User, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 停止生成并把思考期间排队的用户输入退回输入框草稿继续编辑。
    pub(crate) fn stop_workspace_staff_turn(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.staff.ws.turn_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.staff.ws.generating = false;
        let queued = self.staff.ws.pending_wake.drain_queued_inputs();
        if !queued.is_empty() {
            self.staff.drafts.insert(String::new(), queued.join("\n"));
        }
        if let Some(mut reply) = self.staff.ws.streaming_reply.take() {
            reply.finish(ReplyStatus::Stopped, 0);
            self.persist_finished_workspace_reply(reply, cx);
        }
        self.staff.ws.sync_list_count();
        cx.notify();
    }

    /// 启动一轮工作空间常驻幕僚推理（后台线程、多项目沙盒白名单与单调 `seq` 增量上下文）。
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
        let Some(settings) = owner::shared(cx).settings() else {
            return;
        };
        let Some(backend) = config::pick_backend(&settings) else {
            self.staff.error = Some(crate::app::staff::error_message(
                "没有可用的 ACP 后端".to_owned(),
            ));
            cx.notify();
            return;
        };
        let Ok(paths) = norma::orchestration::InstallPaths::for_current_process() else {
            return;
        };
        let Some(state_dir) = config::state_dir() else {
            return;
        };
        let norma_bin = config::shell_safe_bin(&state_dir, paths.bundled_cli);
        let Ok(sandbox_dir) = store.sandbox_dir(&ws_id) else {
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
        let previous_cursor = self.staff.ws.prompt_cursor.clone();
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
            previous_cursor.as_ref(),
        );
        let fresh_image_paths = fresh_user_image_paths(
            &recent_records,
            previous_cursor.as_ref().map_or(0, |c| c.last_seq),
        );
        let staff_token = owner::shared(cx)
            .mint_workspace_staff_token(&ws_id, &meta.session_id)
            .unwrap_or_default();
        let models = settings.models_for(backend.kind);
        let base_env = config::adapter_env(&staff_token, &ws_id, "");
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
            env: brain::staff::gate::staff_env(
                &base_env,
                (!staff_token.is_empty()).then_some(&staff_token),
            ),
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
        let round = meta.round.saturating_add(1);
        let cancel = Arc::new(AtomicBool::new(false));
        self.staff.ws.generating = true;
        self.staff.ws.active_turn_round = round;
        self.staff.ws.turn_cancel = Some(cancel.clone());
        self.staff.ws.streaming_reply = Some(StaffReply::new(round, trigger));
        self.staff.ws.sync_list_count();
        cx.notify();

        let started = Instant::now();
        let (bg_cancel, bg_backend, bg_sandbox, bg_env) = (cancel, backend, sandbox_dir, base_env);
        let work = cx.background_executor().spawn(async move {
            let images = load_fresh_images(&fresh_image_paths);
            let mut session = AcpSession::start_staff_cancellable(&options, &bg_cancel)?;
            session.prompt_observed(
                &prompt_text,
                &images,
                &bg_cancel,
                None,
                &mut |_| {},
                &mut |item| {
                    let _ = item.kind == TraceKind::Reply;
                },
            )
        });
        cx.spawn(async move |app, cx| {
            let result = work.await;
            let _ = app.update(cx, |app, cx| {
                owner::shared(cx).revoke_staff_token(&staff_token);
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str()) {
                    return;
                }
                app.staff.ws.generating = false;
                app.staff.ws.turn_cancel = None;
                let mut reply = app
                    .staff
                    .ws
                    .streaming_reply
                    .take()
                    .unwrap_or_else(|| StaffReply::new(round, trigger));
                let elapsed = started.elapsed().as_millis() as u64;
                match result {
                    Ok(text) => {
                        if !text.trim().is_empty() {
                            reply.push_text(&text);
                        }
                        reply.finish(ReplyStatus::Done, elapsed);
                        app.staff.ws.prompt_cursor = Some(next_cursor);
                        if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                            meta.round = round;
                        }
                    }
                    Err(brain::acp::client::AcpError::Cancelled) => {
                        reply.finish(ReplyStatus::Stopped, elapsed);
                    }
                    Err(error) => {
                        reply.finish(ReplyStatus::Failed, elapsed);
                        app.staff.error = Some(crate::app::staff::error_message(error.to_string()));
                    }
                }
                app.persist_finished_workspace_reply(reply, cx);
                app.maybe_spawn_workspace_summarizer(
                    ws_id.clone(),
                    bg_backend,
                    bg_sandbox,
                    bg_env,
                    cx,
                );
                let queued = app.staff.ws.pending_wake.drain_queued_inputs();
                if !queued.is_empty() {
                    app.send_workspace_staff_message(queued.join("\n"), None, None, cx);
                } else if let Some(next_trigger) = app.staff.ws.pending_wake.take_next(false) {
                    app.start_workspace_staff_turn(next_trigger, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn persist_finished_workspace_reply(&mut self, reply: StaffReply, cx: &mut Context<Self>) {
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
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
                            meta.last_message_seq = record.seq;
                        }
                        app.staff.ws.messages.push(record);
                        app.staff.ws.sync_list_count();
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn maybe_spawn_workspace_summarizer(
        &self,
        ws_id: String,
        backend: brain::Backend,
        sandbox_dir: std::path::PathBuf,
        base_env: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        let Some(meta) = self.staff.ws.session_meta.clone() else {
            return;
        };
        if !should_summarize(&meta, DEFAULT_SUMMARY_STRIDE) {
            return;
        }
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let opts = summarizer_session_options(&backend, None, sandbox_dir, &base_env);
        let watermark = meta.summary_watermark_seq;
        let existing = meta.memory_summary.clone();
        let bg_ws = ws_id.clone();
        let work = cx.background_executor().spawn(async move {
            let dir = store.workspace_dir(&bg_ws);
            let recent = segments::read_recent_dialogue(&dir, 40).ok()?;
            let delta: Vec<_> = recent.into_iter().filter(|r| r.seq > watermark).collect();
            let cancel = AtomicBool::new(false);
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
            if let Some(updated) = work.await {
                let _ = app.update(cx, |app, cx| {
                    if app.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str()) {
                        app.staff.ws.session_meta = Some(updated);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}
