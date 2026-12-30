//! 工作空间常驻幕僚单会话回合调度、流式回复与独立无权限后台摘要器。

use super::workspace_clear::resolve_turn_invoked_skill;
use super::workspace_stream::{
    apply_stream_delta, empty_failed_turn_error, trace_to_stream_delta, WorkspaceStreamDelta,
};
use super::*;
use crate::app::staff::model_settings::{
    build_workspace_staff_session_options, localize_workspace_turn_error, WorkspaceTurnSessionSpec,
};
use crate::app::staff::slash_menu::PendingAfterClearMessage;
use brain::acp::client::AcpSession;
use brain::lane::workspace_prompt::{
    build_workspace_prompt, fresh_user_image_paths, load_fresh_images, WorkspacePromptInput,
};
use brain::session_store::preferences::WorkspaceStaffPreferences;
use norma::protocol::{MessageIntent, ReplyStatus, ReplyTrigger, StaffReply, TaskMessage};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

impl MultisoulApp {
    /// 向当前桌面工作空间常驻幕僚单会话发送可见用户消息（发送时快照模型偏好，思考中排队保留意图/项目）。
    pub(crate) fn send_workspace_staff_message(
        &mut self,
        text: String,
        intent: Option<MessageIntent>,
        area_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !matches!(intent, Some(MessageIntent::ExplainNode { .. })) {
            self.apply_worker_restriction(&text, intent.as_ref(), area_id.as_deref(), cx);
        }
        self.send_workspace_staff_message_with_prefs(text, intent, area_id, None, cx);
    }

    pub(crate) fn send_workspace_staff_message_with_prefs(
        &mut self,
        text: String,
        intent: Option<MessageIntent>,
        area_id: Option<String>,
        prefs_override: Option<WorkspaceStaffPreferences>,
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
        if intent.as_ref().is_some_and(|i| {
            i.wish_id()
                .is_some_and(|wid| self.staff.ws.wish_unavailable(wid))
        }) {
            self.staff.ws.wish_turn.next.clear();
            return;
        }
        if let Some(MessageIntent::ChartMap { wish_id }) = &intent {
            if self
                .staff
                .ws
                .wishes
                .iter()
                .any(|w| &w.id == wish_id && w.map_id.is_some())
                || self.staff.ws.wish_running_protection(wish_id).is_some()
            {
                return;
            }
        }
        let prefs_snapshot =
            prefs_override.unwrap_or_else(|| self.snapshot_workspace_model_preferences());
        if self.staff.ws.slash.clearing_conversation {
            self.staff
                .ws
                .slash
                .pending_after_clear
                .push_back(PendingAfterClearMessage {
                    text: trimmed,
                    intent,
                    area_id,
                    prefs_override: Some(prefs_snapshot),
                });
            cx.notify();
            return;
        }
        if self.staff.ws.generating || self.staff.ws.wish_turn.is_writing() {
            self.staff
                .ws
                .pending_wake
                .push_user_request(trimmed, intent, area_id);
            self.staff
                .ws
                .queued_model_snapshots
                .push_back(prefs_snapshot);
            self.persist_inputs(cx);
            cx.notify();
            return;
        }
        let target_wish = intent
            .as_ref()
            .and_then(|intent| intent.wish_id().map(str::to_owned));
        let epoch = self.staff.ws.slash.conversation_epoch;
        let expected_session_id = self
            .staff
            .ws
            .session_meta
            .as_ref()
            .map(|m| m.session_id.clone());
        let batch = self.staff.ws.wish_turn.begin(target_wish.as_deref());
        let (bg_ws, bg_text) = (ws_id.clone(), trimmed);
        let work = cx.background_executor().spawn(async move {
            let sid = match expected_session_id {
                Some(sid) => sid,
                None => store.load_or_init_session(&bg_ws)?.session_id,
            };
            store.append_message_if_session(
                &bg_ws,
                &sid,
                TaskMessage::User { text: bg_text },
                intent,
                area_id,
            )
        });
        cx.spawn(async move |app, cx| {
            let result = work.await;
            let _ = app.update(cx, |app, cx| {
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str())
                    || app.staff.ws.slash.conversation_epoch != epoch
                {
                    return;
                }
                let Ok(Some(record)) = result else {
                    app.staff.ws.wish_turn.finish(&batch, false);
                    app.send_next_request(cx);
                    cx.notify();
                    return;
                };
                if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                    meta.last_message_seq = record.seq;
                }
                app.staff.ws.active_turn_wish_id = target_wish;
                app.staff.ws.messages.push(record);
                app.persist_inputs(cx);
                app.staff.ws.sync_list_count();
                app.start_workspace_staff_turn_with_prefs(
                    ReplyTrigger::User,
                    Some(prefs_snapshot),
                    cx,
                );
                app.staff
                    .ws
                    .wish_turn
                    .finish(&batch, app.staff.ws.generating);
                cx.notify();
            });
        })
        .detach();
    }

    fn send_next_request(&mut self, cx: &mut Context<Self>) {
        if let Some(q) = self.staff.ws.pending_wake.pop_request() {
            let prefs = self.staff.ws.queued_model_snapshots.pop_front();
            self.send_workspace_staff_message_with_prefs(q.text, q.intent, q.area_id, prefs, cx);
        } else if let Some(trigger) = self.staff.ws.pending_wake.take_next(false) {
            self.start_workspace_staff_turn(trigger, cx);
        }
    }

    pub(crate) fn stop_workspace_staff_turn(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.staff.ws.turn_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.staff.ws.generating = false;

        self.staff.ws.wish_turn.active.clear();
        self.staff.ws.active_turn_round = self.staff.ws.active_turn_round.saturating_add(1);
        if let Some(mut reply) = self.staff.ws.streaming_reply.take() {
            reply.finish(ReplyStatus::Stopped, 0);
            self.commit_workspace_reply(reply, cx);
        }
        self.staff.ws.active_turn_wish_id = None;
        self.staff.ws.sync_list_count();
        self.send_next_request(cx);
        cx.notify();
    }

    /// 启动一轮工作空间常驻幕僚推理（后台探测后端、非阻塞沙盒初始化、单调路由与完整上下文）。
    pub(crate) fn start_workspace_staff_turn(
        &mut self,
        trigger: ReplyTrigger,
        cx: &mut Context<Self>,
    ) {
        self.start_workspace_staff_turn_with_prefs(trigger, None, cx);
    }

    fn start_workspace_staff_turn_with_prefs(
        &mut self,
        trigger: ReplyTrigger,
        prefs_override: Option<WorkspaceStaffPreferences>,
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
        let Some(mut meta) = self.staff.ws.session_meta.clone() else {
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
        let (wishes, maps, focused_map_id, project_roots, projects, recent_records, explain) =
            self.discussion_context(&ws_id, &mut meta, cx);
        let scoped = self.staff.ws.active_turn_wish_id.is_some();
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
        let epoch = self.staff.ws.slash.conversation_epoch;
        let cancel = Arc::new(AtomicBool::new(false));
        self.staff
            .ws
            .turn_errors
            .remove(&self.staff.ws.active_turn_wish_id);
        self.staff.ws.generating = true;
        self.staff.ws.active_turn_round = round;
        self.staff.ws.turn_cancel = Some(cancel.clone());
        self.staff.ws.slash.active_staff_token = Some(staff_token.clone());
        self.staff.ws.streaming_reply = Some(StaffReply::new(round, trigger));
        self.staff.ws.sync_list_count();
        cx.notify();

        let prefs_snapshot =
            prefs_override.unwrap_or_else(|| self.snapshot_workspace_model_preferences());
        let catalog_snapshots = self.brain_catalog_snapshots();
        let started = Instant::now();
        let (bg_ws, bg_token, bg_cancel) = (ws_id.clone(), staff_token.clone(), cancel);
        let (stream_tx, stream_rx) = async_channel::unbounded::<WorkspaceStreamDelta>();
        let drain_rx = stream_rx.clone();
        let work = cx.background_executor().spawn(async move {
            // H11：后端探测、符号链接解析与沙盒建目录全部放在后台线程，零阻塞 GPUI 主线程。
            let invoked_skill = if scoped {
                None
            } else {
                resolve_turn_invoked_skill(&recent_records, &state_dir)?
            };
            let backend = config::pick_backend(&settings)
                .ok_or_else(|| (false, ui::i18n::message("staff.model.no_backend", &[])))?;
            let norma_bin = config::shell_safe_bin(&state_dir, paths.bundled_cli);
            let sandbox_dir = store
                .sandbox_dir(&bg_ws)
                .map_err(|e| (false, crate::app::staff::error_message(e.to_string())))?;
            // H6：每次新起 ACP 子进程均注入完整 Layer 1 + 长期摘要 + 实时状态 + 最近对话，避免 Turn 2+ 丢提示词。
            let (prompt_text, next_cursor) = build_workspace_prompt(
                &WorkspacePromptInput {
                    meta: &meta,
                    projects: &projects,
                    wishes: &wishes,
                    maps: &maps,
                    focused_map_id: focused_map_id.as_deref(),
                    recent_records: &recent_records,
                    invoked_skill: invoked_skill.as_ref(),
                    norma_bin: &norma_bin,
                },
                None,
            );
            // H1：显式传递非空 route_id，使 `norma brain ...` CLI 进程环境完整通过本地校验。
            let route_id = format!("staff-ws:{bg_ws}");
            let base_env = config::adapter_env(&bg_token, &bg_ws, &route_id);
            let mut options = build_workspace_staff_session_options(WorkspaceTurnSessionSpec {
                workspace_id: &bg_ws,
                backend: &backend,
                settings: &settings,
                prefs_snapshot: &prefs_snapshot,
                catalog: catalog_snapshots.get(&backend.kind),
                sandbox_dir: sandbox_dir.clone(),
                project_roots: &project_roots,
                base_env: &base_env,
                staff_token: &bg_token,
            })
            .map_err(|msg| (false, msg))?;
            if explain {
                super::discussion::tool_free(&mut options).ok_or_else(|| {
                    (
                        false,
                        crate::app::staff::error_message(
                            "staff.map_worker.unsupported_host".into(),
                        ),
                    )
                })?;
            }
            if scoped && !explain {
                super::discussion::restrict_planning(
                    &mut options,
                    norma_bin,
                    state_dir,
                    project_roots,
                )
                .ok_or_else(|| {
                    (
                        false,
                        ui::i18n::message("staff.map_worker.unsupported_host", &[]),
                    )
                })?;
            }
            let images = load_fresh_images(&fresh_image_paths);
            let map_err = |err: brain::acp::client::AcpError| {
                (
                    matches!(err, brain::acp::client::AcpError::Cancelled)
                        && bg_cancel.load(Ordering::Relaxed),
                    localize_workspace_turn_error(&err),
                )
            };
            let mut session = if explain {
                AcpSession::start_cancellable(&options, &bg_cancel)
            } else {
                AcpSession::start_workspace_staff_cancellable(&options, &bg_cancel)
            }
            .map_err(map_err)?;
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
            Ok::<_, (bool, ui::i18n::LocalizedText)>((
                text,
                next_cursor,
                backend,
                sandbox_dir,
                base_env,
            ))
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
                            || app.staff.ws.slash.conversation_epoch != epoch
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
                if app.staff.ws.slash.active_staff_token.as_deref() == Some(staff_token.as_str()) {
                    app.staff.ws.slash.active_staff_token = None;
                }
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str())
                    || app.staff.ws.slash.conversation_epoch != epoch
                    || app.staff.ws.active_turn_round != round
                {
                    return;
                }
                app.staff.ws.generating = false;
                app.staff.ws.turn_cancel = None;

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
                let target = app.staff.ws.active_turn_wish_id.clone();
                let mut summarizer_ctx = None;
                match result {
                    Ok((text, next_cursor, backend, sandbox_dir, base_env)) => {
                        if reply.text().trim().is_empty() && !text.trim().is_empty() {
                            reply.push_text(&text);
                        }
                        if let Some(error) = empty_failed_turn_error(&reply, &text) {
                            reply.finish(ReplyStatus::Failed, elapsed);
                            app.staff.ws.turn_errors.insert(target, error);
                        } else {
                            reply.finish(ReplyStatus::Done, elapsed);
                            app.staff.ws.prompt_cursor = Some(next_cursor);
                            if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                                meta.round = round;
                            }
                            if !scoped {
                                summarizer_ctx = Some((backend, sandbox_dir, base_env));
                            }
                        }
                    }
                    Err((true, _)) => {
                        reply.finish(ReplyStatus::Stopped, elapsed);
                    }
                    Err((false, message)) => {
                        reply.finish(ReplyStatus::Failed, elapsed);
                        app.staff.ws.turn_errors.insert(target, message);
                    }
                }
                app.commit_workspace_reply(reply, cx);
                app.staff.ws.active_turn_wish_id = None;
                if let Some((backend, sandbox_dir, base_env)) = summarizer_ctx {
                    app.maybe_spawn_workspace_summarizer(
                        ws_id.clone(),
                        backend,
                        sandbox_dir,
                        base_env,
                        cx,
                    );
                }
                app.send_next_request(cx);
                cx.notify();
            });
        })
        .detach();
    }
}
