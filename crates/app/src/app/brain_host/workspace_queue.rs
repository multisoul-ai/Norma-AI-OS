use super::*;
use crate::app::staff::slash_menu::PendingAfterClearMessage;
use brain::lane::workspace_prompt::QueuedUserInput;
use brain::session_store::preferences::WorkspaceStaffPreferences;
use norma::protocol::{MessageIntent, ReplyTrigger, TaskMessage};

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
        self.send_workspace_staff_message_with_prefs(text, intent, area_id, None, None, cx);
    }

    pub(crate) fn send_workspace_staff_message_with_prefs(
        &mut self,
        text: String,
        intent: Option<MessageIntent>,
        area_id: Option<String>,
        prefs_override: Option<WorkspaceStaffPreferences>,
        request_id: Option<String>,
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
                .queued_inputs
                .push(QueuedUserInput {
                    text: trimmed,
                    intent,
                    area_id,
                    request_id: request_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                });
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
        self.staff.ws.drafts.writing = request_id.as_ref().map(|id| {
            (
                QueuedUserInput {
                    request_id: id.clone(),
                    text: trimmed.clone(),
                    intent: intent.clone(),
                    area_id: area_id.clone(),
                },
                prefs_snapshot.clone(),
            )
        });
        let (bg_ws, bg_text) = (ws_id.clone(), trimmed);
        let work = cx.background_executor().spawn(async move {
            let sid = match expected_session_id {
                Some(sid) => sid,
                None => store.load_or_init_session(&bg_ws)?.session_id,
            };
            store.append_request_if_session(
                &bg_ws,
                &sid,
                TaskMessage::User { text: bg_text },
                intent,
                area_id,
                request_id.as_deref(),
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
                let writing = app.staff.ws.drafts.writing.take();
                let Ok(Some(record)) = result else {
                    app.staff.ws.drafts.saved.pending.extend(writing);
                    app.persist_inputs(cx);
                    app.staff.ws.wish_turn.finish(&batch, false);
                    app.send_next_request(cx);
                    cx.notify();
                    return;
                };
                if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                    meta.last_message_seq = record.seq;
                }
                app.staff.ws.active_turn_wish_id = target_wish;
                app.staff.ws.active_explanation = record
                    .intent
                    .clone()
                    .filter(|i| matches!(i, MessageIntent::ExplainNode { .. }));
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

    pub(super) fn send_next_request(&mut self, cx: &mut Context<Self>) {
        if let Some(q) = self.staff.ws.pending_wake.pop_request() {
            let prefs = self.staff.ws.queued_model_snapshots.pop_front();
            self.send_workspace_staff_message_with_prefs(
                q.text,
                q.intent,
                q.area_id,
                prefs,
                Some(q.request_id),
                cx,
            );
        } else if let Some(trigger) = self.staff.ws.pending_wake.take_next(false) {
            self.start_workspace_staff_turn(trigger, cx);
        }
    }
}
