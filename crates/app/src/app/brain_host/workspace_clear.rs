//! 工作空间幕僚 `/clear` 会话清空状态机、防迟到持久化收口与当轮技能正文解析。

use super::*;
use crate::app::staff::slash_menu::localize_skill_unavailable;
use crate::app::staff::slash_menu::ClearConversationConfirm;
use brain::session_store::now_ms;
use brain::session_store::segments::{self, SessionMessageRecord};
use brain::skills::{load_skill_instruction, LoadedSkillInstruction};
use gpui::Focusable;
use norma::protocol::{MessageIntent, StaffReply, TaskMessage};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Instant;

/// 提取最新一条已完成幕僚回复之后的未回复 `InvokeSkill` 意图，并在后台线程复验加载其 `SKILL.md`。
pub(super) fn resolve_turn_invoked_skill(
    recent_records: &[SessionMessageRecord],
    state_dir: &Path,
) -> Result<Option<LoadedSkillInstruction>, (bool, ui::i18n::LocalizedText)> {
    let last_staff_seq = recent_records
        .iter()
        .rev()
        .find_map(|r| match &r.message {
            TaskMessage::Staff(reply) if !reply.is_running() => Some(r.seq),
            _ => None,
        })
        .unwrap_or(0);
    let Some((skill_name, skill_path)) = recent_records
        .iter()
        .rev()
        .filter(|r| r.seq > last_staff_seq)
        .find_map(|r| match &r.intent {
            Some(MessageIntent::InvokeSkill {
                skill_name,
                skill_path,
                ..
            }) => Some((skill_name.clone(), skill_path.clone())),
            _ => None,
        })
    else {
        return Ok(None);
    };
    load_skill_instruction(&skill_name, Path::new(&skill_path), Some(state_dir))
        .map(Some)
        .map_err(|reason| (false, localize_skill_unavailable(&reason)))
}

impl MultisoulApp {
    pub(crate) fn request_clear_workspace_conversation(&mut self, cx: &mut Context<Self>) {
        self.staff.ws.slash.menu.close_immediate();
        self.staff.model_picker.close_immediate();
        self.staff.ws.slash.clear_conversation_confirm = Some(ClearConversationConfirm {
            message_count: self.staff.ws.messages.len(),
            had_running_turn: self.staff.ws.generating,
        });
        cx.notify();
    }

    pub(crate) fn user_cancel_clear_conversation(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.staff.ws.slash.clear_conversation_confirm = None;
        if let Some(input) = self.staff.input.as_ref() {
            input.focus_handle(cx).focus(window, cx);
        } else {
            self.focus_handle.focus(window, cx);
        }
        cx.notify();
    }

    /// 确认 `/clear`：立即中止在途回合与摘要器（绝不落盘半截回复），轮换 `session_id` 并后台擦除历史分段；
    /// 保留愿望、推进图、待决事项、在跑 Worker、模型偏好与其他工作空间。
    pub(crate) fn user_confirm_clear_conversation(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .staff
            .ws
            .slash
            .clear_conversation_confirm
            .take()
            .is_none()
        {
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some(store) = self.workspace_session_store() else {
            return;
        };

        self.staff.ws.slash.selected_skill = None;
        self.staff.ws.slash.menu.close_immediate();
        self.staff.ws.slash.menu.dismissed_text = None;
        if let Some(input) = self.staff.input.clone() {
            if input.read(cx).value().trim() == "/clear" {
                input.update(cx, |s, cx| s.set_value("", window, cx));
            }
            input.focus_handle(cx).focus(window, cx);
        }

        if let Some(cancel) = self.staff.ws.turn_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(cancel) = self.staff.ws.summary_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(tok) = self.staff.ws.slash.active_staff_token.take() {
            owner::shared(cx).revoke_staff_token(&tok);
        }

        self.staff.ws.generating = false;
        self.staff.ws.summarizing = false;
        self.staff.ws.turn_errors.clear();
        self.staff.ws.active_turn_wish_id = None;
        self.staff.ws.active_explanation = None;
        self.staff.ws.wish_turn.active.clear();
        self.staff.ws.wish_turn.next.clear();
        self.staff.ws.streaming_reply = None;
        self.staff.ws.messages.clear();
        self.staff.ws.has_more_messages = false;
        self.staff.ws.loading_more_messages = false;
        self.staff.ws.memory_card_open = false;
        self.staff.ws.highlighted_message = None;
        self.staff.ws.prompt_cursor = None;
        self.staff.ws.pending_wake.clear();
        self.staff.ws.queued_model_snapshots.clear();
        self.staff.ws.slash.pending_after_clear.clear();
        self.staff.error = None;

        let clear_epoch = self.staff.ws.slash.conversation_epoch.wrapping_add(1);
        self.staff.ws.slash.conversation_epoch = clear_epoch;
        self.staff.ws.active_turn_round = self.staff.ws.active_turn_round.saturating_add(1);

        let new_session_id = uuid::Uuid::new_v4().simple().to_string();
        if let Some(meta) = self.staff.ws.session_meta.as_mut() {
            meta.session_id = new_session_id.clone();
            meta.acp_session_id = None;
            meta.memory_summary.clear();
            meta.summary_watermark_seq = 0;
            meta.prompt_cursor_seq = 0;
            meta.last_message_seq = 0;
            meta.segment_index = 0;
            meta.round = 0;
            meta.updated_at_ms = now_ms();
        }
        self.staff.ws.sync_list_count();
        self.staff.ws.slash.clearing_conversation = true;
        cx.notify();

        let bg_ws = ws_id.clone();
        let mut drafts = self.staff.ws.drafts.saved.clone();
        drafts.session = new_session_id.clone();
        drafts.focus = Some(
            self.staff
                .ws
                .chat_wish()
                .map(|w| w.id.clone())
                .unwrap_or_default(),
        );
        drafts.generation = 1;
        drafts.pending.clear();
        drafts.parents.retain(|_, v| v.trim() != "/clear");
        let work = cx.background_executor().spawn(async move {
            let meta = store.clear_conversation_with_session_id(&bg_ws, new_session_id)?;
            store.save_drafts(&bg_ws, &drafts)?;
            Ok::<_, std::io::Error>((meta, drafts))
        });
        cx.spawn(async move |app, cx| {
            let result = work.await;
            let _ = app.update(cx, |app, cx| {
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str())
                    || app.staff.ws.slash.conversation_epoch != clear_epoch
                {
                    return;
                }
                app.staff.ws.slash.clearing_conversation = false;
                match result {
                    Ok((meta, drafts)) => {
                        app.staff.ws.session_meta = Some(meta);
                        app.restore_staff_drafts(drafts);
                        app.flush_pending_after_clear(cx);
                    }
                    Err(err) => {
                        app.staff.error = Some(ui::i18n::message(
                            "staff.clear.failed",
                            &[("reason", err.to_string())],
                        ));
                        app.staff.ws.slash.pending_after_clear.clear();
                        app.staff.ws.session_meta = None;
                        app.ensure_workspace_staff_loaded(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn flush_pending_after_clear(&mut self, cx: &mut Context<Self>) {
        while let Some(item) = self.staff.ws.slash.pending_after_clear.pop_front() {
            self.send_workspace_staff_message_with_prefs(
                item.text,
                item.intent,
                item.area_id,
                item.prefs_override,
                None,
                cx,
            );
        }
    }

    /// 同步推入内存消息避免流式回复与落盘间隙闪烁，后台按 `session_id` 持久化后回填权威 `seq`。
    pub(super) fn commit_workspace_reply(&mut self, reply: StaffReply, cx: &mut Context<Self>) {
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some(expected_session_id) = self
            .staff
            .ws
            .session_meta
            .as_ref()
            .map(|m| m.session_id.clone())
        else {
            return;
        };
        let epoch = self.staff.ws.slash.conversation_epoch;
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
        let intent = self.staff.ws.explanation().cloned().or_else(|| {
            self.staff
                .ws
                .active_turn_wish_id
                .clone()
                .map(|wish_id| MessageIntent::AttachWish { wish_id })
        });
        let idx = self.staff.ws.messages.len();
        self.staff.ws.messages.push(SessionMessageRecord {
            seq: optimistic_seq,
            at_ms: now_ms(),
            message: TaskMessage::Staff(reply.clone()),
            intent: intent.clone(),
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
            store.append_message_if_session(
                &bg_ws,
                &expected_session_id,
                TaskMessage::Staff(reply),
                intent,
                None,
            )
        });
        cx.spawn(async move |app, cx| {
            if let Ok(Some(record)) = work.await {
                let _ = app.update(cx, |app, cx| {
                    if app.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str())
                        && app.staff.ws.slash.conversation_epoch == epoch
                    {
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

    pub(crate) fn load_more_workspace_messages(&mut self, cx: &mut Context<Self>) {
        if self.staff.ws.loading_more_messages || !self.staff.ws.has_more_messages {
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some(before_seq) = self.staff.ws.messages.first().map(|r| r.seq) else {
            return;
        };
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let epoch = self.staff.ws.slash.conversation_epoch;
        self.staff.ws.loading_more_messages = true;
        let load_ws = ws_id.clone();
        let work = cx.background_executor().spawn(async move {
            segments::read_page(&store.workspace_dir(&load_ws), Some(before_seq), 60)
        });
        cx.spawn(async move |app, cx| {
            let result = work.await;
            let _ = app.update(cx, |app, cx| {
                app.staff.ws.loading_more_messages = false;
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str())
                    || app.staff.ws.slash.conversation_epoch != epoch
                {
                    return;
                }
                if let Ok(mut older) = result {
                    app.staff.ws.has_more_messages =
                        older.first().is_some_and(|first| first.seq > 1);
                    let added = older.len();
                    older.append(&mut app.staff.ws.messages);
                    app.staff.ws.messages = older;
                    app.staff.ws.prepend_list_items(added);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn jump_to_workspace_message_seq(&mut self, seq: u64, cx: &mut Context<Self>) {
        if let Some(pos) = self.staff.ws.messages.iter().position(|r| r.seq == seq) {
            self.staff.ws.highlighted_message = Some((seq, Instant::now()));
            self.staff.ws.list_state.scroll_to_reveal_item(pos);
            cx.notify();
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let epoch = self.staff.ws.slash.conversation_epoch;
        let load_ws = ws_id.clone();
        let work = cx.background_executor().spawn(async move {
            segments::read_around_seq(&store.workspace_dir(&load_ws), seq, 30)
        });
        cx.spawn(async move |app, cx| {
            if let Ok(window_records) = work.await {
                let _ = app.update(cx, |app, cx| {
                    if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str())
                        || app.staff.ws.slash.conversation_epoch != epoch
                    {
                        return;
                    }
                    if !window_records.is_empty() {
                        app.staff.ws.messages = window_records;
                        app.staff.ws.has_more_messages =
                            app.staff.ws.messages.first().is_some_and(|r| r.seq > 1);
                        app.staff.ws.sync_list_count();
                        if let Some(pos) = app.staff.ws.messages.iter().position(|r| r.seq == seq) {
                            app.staff.ws.highlighted_message = Some((seq, Instant::now()));
                            app.staff.ws.list_state.scroll_to_reveal_item(pos);
                        }
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}
