//! Worker 运行态回流到工作空间常驻单会话、知识地图状态同步与永久决策账本镜像。

use super::*;
use brain::knowledge_map::{
    clear_worker_question, mark_worker_failed, mark_worker_finished_pending_review,
    recover_unconfirmed_worker, set_worker_question,
};
use brain::session_store::{now_ms, segments};
use norma::protocol::{
    DecisionRecord, NodeStatus, NodeWorkerState, ReplyTrigger, TaskMessage, WorkerFailure,
    WorkerOutcome, WorkerPhase,
};

fn to_worker_outcome(outcome: Outcome) -> WorkerOutcome {
    match outcome {
        Outcome::Succeeded => WorkerOutcome::Succeeded,
        Outcome::Failed => WorkerOutcome::Failed,
        Outcome::Interrupted => WorkerOutcome::Interrupted,
    }
}

impl MultisoulApp {
    /// Worker 结束时同步工作空间单会话与知识地图：更新空闲可复用池、写入 `WorkerFinished`、
    /// 更新地图节点（`FinishedPendingReview`/`Failed`）并自动唤醒幕僚继续推进后续 AI 节点。
    pub(crate) fn sync_workspace_worker_outcome(
        &mut self,
        dispatch_id: &str,
        outcome: Outcome,
        reason: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.desktop_host.clone() {
            let d = dispatch_id.to_owned();
            let r = reason.to_owned();
            // 脱离当前子项目 `MultisoulApp` 的 update 借用帧，防止宿主读取各项目状态时触发 GPUI 重入 panic。
            cx.defer(move |cx| {
                let _ = host.update(cx, |host, cx| {
                    host.sync_workspace_worker_outcome(&d, outcome, &r, cx);
                });
            });
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let worker_outcome = to_worker_outcome(outcome);
        let mut matched_worker = false;
        let mut worker_card_id: Option<u64> = None;
        let mut worker_area_id: Option<String> = None;
        let mut updated_meta = None;
        if let Some(meta) = self.staff.ws.session_meta.as_mut() {
            if let Some(w) = meta
                .active_workers
                .iter_mut()
                .find(|w| w.dispatch_id == dispatch_id)
            {
                if matches!(w.phase, WorkerPhase::Finished(_)) {
                    // 同一 dispatch_id 已被先前回调结算，幂等跳过防止重复写 WorkerFinished 触发空转。
                    return;
                }
                w.phase = WorkerPhase::Finished(worker_outcome);
                matched_worker = true;
                worker_card_id = w.card_id;
                worker_area_id = w.area_id.clone();
                meta.updated_at_ms = now_ms();
                updated_meta = Some(meta.clone());
            }
        }

        let mut changed_maps = Vec::new();
        for map in self.staff.ws.maps.values_mut() {
            let found = map
                .nodes
                .iter()
                .find(|n| n.dispatch_id.as_deref() == Some(dispatch_id))
                .map(|n| (n.id.clone(), n.card_ref.clone(), n.area_id.clone()));
            let Some((node_id, card_ref, area_id)) = found else {
                continue;
            };
            if worker_card_id.is_none() {
                worker_card_id = card_ref.as_ref().map(|(_, id)| *id);
            }
            if worker_area_id.is_none() {
                worker_area_id = card_ref.map(|(a, _)| a).or(area_id);
            }
            let updated = match outcome {
                Outcome::Succeeded => {
                    mark_worker_finished_pending_review(map, &node_id, now_ms()).is_ok()
                }
                Outcome::Failed | Outcome::Interrupted => {
                    mark_worker_failed(map, &node_id, reason.to_owned(), now_ms()).is_ok()
                }
            };
            if updated {
                changed_maps.push(map.clone());
            }
        }
        if !matched_worker && changed_maps.is_empty() {
            return;
        }

        // 先将 Worker 结果消息推入单会话内存与持久层，再唤醒幕僚，保证下一轮立刻看到结果与可复用卡片。
        let msg = TaskMessage::WorkerFinished {
            node_id: worker_card_id.unwrap_or(0),
            dispatch_id: dispatch_id.to_owned(),
            outcome: worker_outcome,
            text: reason.to_owned(),
        };
        self.append_workspace_worker_message(
            &ws_id,
            worker_area_id,
            msg,
            updated_meta,
            changed_maps,
            cx,
        );
        self.start_workspace_staff_turn(ReplyTrigger::Event, cx);
        cx.notify();
    }

    /// 15 秒未收到投递确认时仅标记 `Failed(Unconfirmed)` 与 `WorkerNeedsAttention`，不标为终态 `Finished`，
    /// 保证卡片晚到确认时自动恢复运行，且后续真实 `Done` 完成不会被幂等守卫丢弃。
    pub(crate) fn sync_workspace_worker_unconfirmed(
        &mut self,
        dispatch_id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.desktop_host.clone() {
            let d = dispatch_id.to_owned();
            cx.defer(move |cx| {
                let _ = host.update(cx, |host, cx| {
                    host.sync_workspace_worker_unconfirmed(&d, cx);
                });
            });
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let mut matched_worker = false;
        let mut worker_card_id: Option<u64> = None;
        let mut worker_area_id: Option<String> = None;
        let mut updated_meta = None;
        if let Some(meta) = self.staff.ws.session_meta.as_mut() {
            if let Some(w) = meta
                .active_workers
                .iter_mut()
                .find(|w| w.dispatch_id == dispatch_id)
            {
                if matches!(
                    w.phase,
                    WorkerPhase::Running
                        | WorkerPhase::Waiting
                        | WorkerPhase::Finished(_)
                        | WorkerPhase::Failed(WorkerFailure::Unconfirmed)
                ) {
                    return;
                }
                w.phase = WorkerPhase::Failed(WorkerFailure::Unconfirmed);
                matched_worker = true;
                worker_card_id = w.card_id;
                worker_area_id = w.area_id.clone();
                meta.updated_at_ms = now_ms();
                updated_meta = Some(meta.clone());
            }
        }
        let mut changed_maps = Vec::new();
        for map in self.staff.ws.maps.values_mut() {
            let found = map
                .nodes
                .iter()
                .find(|n| {
                    n.dispatch_id.as_deref() == Some(dispatch_id)
                        && n.status == NodeStatus::Running
                        && n.worker_state == Some(NodeWorkerState::Active)
                })
                .map(|n| (n.id.clone(), n.card_ref.clone(), n.area_id.clone()));
            let Some((node_id, card_ref, area_id)) = found else {
                continue;
            };
            if worker_card_id.is_none() {
                worker_card_id = card_ref.as_ref().map(|(_, id)| *id);
            }
            if worker_area_id.is_none() {
                worker_area_id = card_ref.map(|(a, _)| a).or(area_id);
            }
            if mark_worker_failed(
                map,
                &node_id,
                "staff.worker_needs_attention".to_owned(),
                now_ms(),
            )
            .is_ok()
            {
                changed_maps.push(map.clone());
            }
        }
        if !matched_worker && changed_maps.is_empty() {
            return;
        }
        let msg = TaskMessage::WorkerNeedsAttention {
            node_id: worker_card_id.unwrap_or(0),
            dispatch_id: dispatch_id.to_owned(),
        };
        self.append_workspace_worker_message(
            &ws_id,
            worker_area_id,
            msg,
            updated_meta,
            changed_maps,
            cx,
        );
        cx.notify();
    }

    /// 卡片确认进入运行（含 15 秒窗口后晚到确认）：把 `active_workers` 置为 `Running`，
    /// 并自动把此前仅因 `staff.worker_needs_attention` 标红的推进图节点恢复为运行中。
    pub(crate) fn sync_workspace_worker_running(
        &mut self,
        dispatch_id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.desktop_host.clone() {
            let d = dispatch_id.to_owned();
            cx.defer(move |cx| {
                let _ = host.update(cx, |host, cx| {
                    host.sync_workspace_worker_running(&d, cx);
                });
            });
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let mut updated_meta = None;
        if let Some(meta) = self.staff.ws.session_meta.as_mut() {
            if let Some(w) = meta
                .active_workers
                .iter_mut()
                .find(|w| w.dispatch_id == dispatch_id)
            {
                if !matches!(w.phase, WorkerPhase::Finished(_) | WorkerPhase::Running) {
                    w.phase = WorkerPhase::Running;
                    meta.updated_at_ms = now_ms();
                    updated_meta = Some(meta.clone());
                }
            }
        }
        let mut changed_maps = Vec::new();
        for map in self.staff.ws.maps.values_mut() {
            let Some(node_id) = map
                .nodes
                .iter()
                .find(|n| n.dispatch_id.as_deref() == Some(dispatch_id))
                .map(|n| n.id.clone())
            else {
                continue;
            };
            if recover_unconfirmed_worker(map, &node_id, now_ms()).is_some() {
                changed_maps.push(map.clone());
            }
        }
        if updated_meta.is_none() && changed_maps.is_empty() {
            return;
        }
        if let Some(store) = self.workspace_session_store() {
            cx.background_executor()
                .spawn(async move {
                    if let Some(meta) = updated_meta {
                        let _ = store.save_session(&meta);
                    }
                    for map in changed_maps {
                        let _ = store.save_map(&ws_id, &map);
                    }
                })
                .detach();
        }
        cx.notify();
    }

    fn append_workspace_worker_message(
        &mut self,
        ws_id: &str,
        worker_area_id: Option<String>,
        msg: TaskMessage,
        updated_meta: Option<brain::session_store::StaffSessionMeta>,
        changed_maps: Vec<norma::protocol::KnowledgeMap>,
        cx: &mut Context<Self>,
    ) {
        let is_active_ws = self.desktop_workspace.active_id.as_deref() == Some(ws_id);
        let epoch = self.staff.ws.slash.conversation_epoch;
        let expected_session_id = is_active_ws
            .then(|| {
                self.staff
                    .ws
                    .session_meta
                    .as_ref()
                    .map(|m| m.session_id.clone())
            })
            .flatten();
        let can_push = is_active_ws && !self.staff.ws.slash.clearing_conversation;
        let msg_idx = if can_push {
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
                message: msg.clone(),
                intent: None,
                area_id: worker_area_id.clone(),
            });
            if let Some(meta) = self.staff.ws.session_meta.as_mut() {
                meta.last_message_seq = optimistic_seq;
            }
            self.staff.ws.sync_list_count();
            Some(idx)
        } else {
            None
        };

        if let Some(store) = self.workspace_session_store() {
            let bg_ws = ws_id.to_owned();
            let ws_check = ws_id.to_owned();
            let work = cx.background_executor().spawn(async move {
                if let Some(meta) = updated_meta {
                    let _ = store.save_session(&meta);
                }
                for map in changed_maps {
                    let _ = store.save_map(&bg_ws, &map);
                }
                let sid = match expected_session_id {
                    Some(sid) => sid,
                    None => store.load_or_init_session(&bg_ws).ok()?.session_id,
                };
                store
                    .append_message_if_session(&bg_ws, &sid, msg, None, worker_area_id)
                    .ok()
                    .flatten()
            });
            cx.spawn(async move |app, cx| {
                if let Some(record) = work.await {
                    let _ = app.update(cx, |app, cx| {
                        if app.desktop_workspace.active_id.as_deref() == Some(ws_check.as_str())
                            && app.staff.ws.slash.conversation_epoch == epoch
                        {
                            if let Some(idx) = msg_idx {
                                if let Some(slot) = app.staff.ws.messages.get_mut(idx) {
                                    slot.seq = record.seq;
                                    slot.at_ms = record.at_ms;
                                }
                            }
                            if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                                meta.last_message_seq = meta.last_message_seq.max(record.seq);
                            }
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        }
    }

    /// Worker 提出/回答问题时同步关联地图节点 `WaitingHitl` 状态（D23）。
    pub(crate) fn sync_workspace_worker_question(
        &mut self,
        dispatch_id: Option<&str>,
        question_id: &str,
        answered_summary: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.desktop_host.clone() {
            let d = dispatch_id.map(str::to_owned);
            let q = question_id.to_owned();
            let s = answered_summary.clone();
            cx.defer(move |cx| {
                let _ = host.update(cx, |host, cx| {
                    host.sync_workspace_worker_question(d.as_deref(), &q, s, cx);
                });
            });
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let mut changed = Vec::new();
        for map in self.staff.ws.maps.values_mut() {
            let ok = if let Some(dispatch) = dispatch_id {
                map.nodes
                    .iter()
                    .find(|n| n.dispatch_id.as_deref() == Some(dispatch))
                    .map(|n| n.id.clone())
                    .is_some_and(|node_id| {
                        set_worker_question(map, &node_id, question_id.to_owned(), now_ms()).is_ok()
                    })
            } else {
                clear_worker_question(map, question_id, answered_summary.clone(), now_ms())
                    .is_some()
            };
            if ok {
                changed.push(map.clone());
            }
        }
        if !changed.is_empty() {
            if let Some(store) = self.workspace_session_store() {
                cx.background_executor()
                    .spawn(async move {
                        for map in changed {
                            let _ = store.save_map(&ws_id, &map);
                        }
                    })
                    .detach();
            }
            cx.notify();
        }
    }

    /// 把主大脑派发与审批放行/拒绝镜像写入工作空间永久决策账本 `staff_decisions.jsonl`（D27）。
    pub(crate) fn mirror_workspace_decision(
        &mut self,
        record: DecisionRecord,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.desktop_host.clone() {
            let rec = record.clone();
            cx.defer(move |cx| {
                let _ = host.update(cx, |host, cx| host.mirror_workspace_decision(rec, cx));
            });
            return;
        }
        if self.desktop_workspace.active_id.as_deref() == Some(record.desktop_workspace_id.as_str())
        {
            self.staff.ws.decisions.insert(0, record.clone());
        }
        if let Some(store) = self.workspace_session_store() {
            cx.background_executor()
                .spawn(async move {
                    let _ = store.append_decision(&record);
                })
                .detach();
        }
    }
}
