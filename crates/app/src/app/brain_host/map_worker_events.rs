//! 推进图唯一 ACP Worker 的 UI 事件消费泵与 D11 标准 Subagent 回合交卷唤醒逻辑。

use super::map_worker_runtime::MapWorkerUiEvent;
use super::*;
use crate::app::staff::workspace_state::{PendingMapWorkerPermission, PendingMapWorkerQuestion};
use norma::protocol::{MapWorkerRun, MapWorkerStatus, TaskMessage, WorkerOutcome};
use ui::i18n::format as tf;

struct WorkerTurnReport {
    ws_id: String,
    map_id: String,
    run: MapWorkerRun,
    summary: String,
    error: Option<String>,
    leftover_running_nodes: Vec<String>,
}

impl MultisoulApp {
    pub(super) fn allow_paused_worker_event(event: &MapWorkerUiEvent) -> bool {
        match event {
            MapWorkerUiEvent::Snapshot { map, .. } => map
                .host_schedule
                .as_ref()
                .is_some_and(|s| s.control == norma::protocol::HostControl::Paused),
            MapWorkerUiEvent::TraceAppended { entry, .. } => {
                (entry.kind == norma::protocol::MapWorkerTraceKind::System
                    && matches!(
                        entry.title.as_str(),
                        "staff.map_worker.full_enabled" | "staff.map_worker.full_revoked"
                    ))
                    || (entry.kind == norma::protocol::MapWorkerTraceKind::Permission
                        && entry.title == "staff.map_worker.full_allowed")
            }
            _ => false,
        }
    }

    pub(super) fn spawn_map_worker_event_pump(
        &mut self,
        ws_id: String,
        map_id: String,
        run_id: String,
        ui_rx: async_channel::Receiver<MapWorkerUiEvent>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |app, cx| {
            while let Ok(event) = ui_rx.recv().await {
                let ok = app
                    .update(cx, |app, cx| {
                        let accept = |app: &Self, event: &MapWorkerUiEvent| {
                            if app.worker_event_current(&ws_id, &map_id, &run_id) {
                                return true;
                            }
                            // 暂停后仍要接收落盘的中断快照或本运行撤权审计，不能让旧运行的许可和活动复活。
                            let current_run =
                                super::map_worker_runtime::active_run_id(&ws_id, &map_id);
                            let same_or_ended = current_run.as_deref() == Some(run_id.as_str())
                                || (current_run.is_none()
                                    && matches!(event, MapWorkerUiEvent::TraceAppended { .. }));
                            same_or_ended && Self::allow_paused_worker_event(event)
                        };
                        if !accept(app, &event) {
                            return;
                        }
                        app.handle_map_worker_ui_event(event, cx);
                        // 同一次 GPUI 更新内的 notify 会合并，保持权限、提问和执行记录的到达顺序。
                        for _ in 1..64 {
                            let Ok(event) = ui_rx.try_recv() else { break };
                            if accept(app, &event) {
                                app.handle_map_worker_ui_event(event, cx);
                            }
                        }
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();
    }

    fn handle_map_worker_ui_event(&mut self, event: MapWorkerUiEvent, cx: &mut Context<Self>) {
        match event {
            MapWorkerUiEvent::Delivered { ws_id, map, wishes } => {
                let ws = &mut self.staff.ws;
                if self.desktop_workspace.active_id.as_ref() == Some(&ws_id)
                    && ws
                        .maps
                        .get(&map.id)
                        .is_none_or(|m| m.revision <= map.revision)
                    && ws.apply_wishes_snapshot(wishes.wishes, wishes.version)
                {
                    if let Some(run) = ws.map_worker_runs.get_mut(&map.id) {
                        run.status = MapWorkerStatus::Completed;
                        run.pause_reason = None;
                        run.last_summary = map.delivery.versions.last().map(|v| v.report.clone());
                    }
                    ws.maps.insert(map.id.clone(), *map);
                    ws.refresh_worker_waiting_status();
                    cx.notify();
                }
            }
            MapWorkerUiEvent::Snapshot { ws_id, map } => {
                if self.desktop_workspace.active_id.as_ref() == Some(&ws_id)
                    && self
                        .staff
                        .ws
                        .maps
                        .get(&map.id)
                        .is_none_or(|m| m.revision <= map.revision)
                {
                    self.staff.ws.maps.insert(map.id.clone(), *map);
                    cx.notify();
                }
            }
            MapWorkerUiEvent::RunUpdated { ws_id, run } => {
                if self.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str()) {
                    self.staff
                        .ws
                        .map_worker_runs
                        .insert(run.map_id.clone(), run);
                    self.staff.ws.refresh_worker_waiting_status();
                    cx.notify();
                }
            }
            MapWorkerUiEvent::TraceAppended {
                ws_id,
                map_id,
                entry,
            } => {
                if self.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str()) {
                    let list = self
                        .staff
                        .ws
                        .map_worker_traces
                        .entry(map_id.clone())
                        .or_default();
                    list.push(entry);
                    if list.len() > 200 {
                        let drop_n = list.len() - 200;
                        list.drain(0..drop_n);
                    }
                    self.notify_worker_trace(&map_id, cx);
                }
            }
            MapWorkerUiEvent::PermissionRequested {
                ws_id,
                request,
                reply_tx,
            } => {
                self.staff
                    .ws
                    .worker_requests
                    .entry(ws_id)
                    .or_default()
                    .permissions
                    .push(PendingMapWorkerPermission {
                        request_id: request.request_id,
                        map_id: request.map_id,
                        tool: request.tool,
                        summary: request.summary,
                        reason: request.reason,
                        reply_tx,
                    });
                self.staff.ws.refresh_worker_waiting_status();
                cx.notify();
            }
            MapWorkerUiEvent::QuestionRequested {
                ws_id,
                request,
                reply_tx,
            } => {
                self.staff
                    .ws
                    .worker_requests
                    .entry(ws_id)
                    .or_default()
                    .questions
                    .push(PendingMapWorkerQuestion {
                        question_id: request.question_id,
                        map_id: request.map_id,
                        items: request.items,
                        selected: Default::default(),
                        reply_tx,
                    });
                self.staff.ws.refresh_worker_waiting_status();
                cx.notify();
            }
            MapWorkerUiEvent::RequestClosed { ws_id, id } => {
                if let Some(requests) = self.staff.ws.worker_requests.get_mut(&ws_id) {
                    requests.permissions.retain(|p| p.request_id != id);
                    requests.questions.retain(|q| q.question_id != id);
                    if requests.permissions.is_empty() && requests.questions.is_empty() {
                        self.staff.ws.worker_requests.remove(&ws_id);
                    }
                    self.staff.ws.refresh_worker_waiting_status();
                    cx.notify();
                }
            }
            MapWorkerUiEvent::TurnFinished {
                ws_id,
                map_id,
                run,
                summary,
                error,
                leftover_running_nodes,
            } => {
                self.on_map_worker_turn_finished(
                    WorkerTurnReport {
                        ws_id,
                        map_id,
                        run,
                        summary,
                        error,
                        leftover_running_nodes,
                    },
                    cx,
                );
            }
            MapWorkerUiEvent::Exited {
                ws_id,
                map_id,
                run_id,
            } => {
                if self.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str()) {
                    if let Some(run) = self.staff.ws.map_worker_runs.get_mut(&map_id) {
                        if run.run_id == run_id && run.status.is_active() {
                            run.status = MapWorkerStatus::Idle;
                        }
                    }
                    cx.notify();
                }
            }
        }
    }

    /// D11 标准 Subagent 交卷回报：无论正常到人工关卡、失败还是漏标 running 节点，均记录交卷回执并唤醒 Super 统一验收汇报。
    fn on_map_worker_turn_finished(&mut self, report: WorkerTurnReport, cx: &mut Context<Self>) {
        let WorkerTurnReport {
            ws_id,
            map_id,
            run,
            summary,
            error,
            leftover_running_nodes,
        } = report;
        let run_id = run.run_id.clone();
        let outcome = if error.is_some() {
            WorkerOutcome::Failed
        } else if run.status == MapWorkerStatus::PausedHitl && !leftover_running_nodes.is_empty() {
            WorkerOutcome::Interrupted
        } else {
            WorkerOutcome::Succeeded
        };
        let mut report_text = tf(
            "staff.map_worker.report",
            &[("map", map_id.clone()), ("backend", run.backend.clone())],
        );
        if !leftover_running_nodes.is_empty() {
            report_text.push('\n');
            report_text.push_str(&tf(
                "staff.map_worker.unsettled",
                &[("nodes", leftover_running_nodes.join(", "))],
            ));
        }
        if let Some(reason) = run.pause_reason.as_deref().filter(|s| !s.trim().is_empty()) {
            let detail = crate::app::staff::known_error_message(reason)
                .map(|message| message.to_string())
                .unwrap_or_else(|| reason.to_owned());
            report_text.push('\n');
            report_text.push_str(&detail);
        }
        if let Some(err) = error {
            tracing::warn!(%map_id, reason = %err, "map worker turn failed");
            let detail = crate::app::staff::known_error_message(&err)
                .map(|message| message.to_string())
                .unwrap_or(err);
            report_text.push('\n');
            report_text.push_str(&detail);
        } else if !summary.trim().is_empty() {
            report_text.push('\n');
            report_text.push_str(summary.trim());
        }
        let msg = TaskMessage::WorkerFinished {
            node_id: 0,
            dispatch_id: run.run_id.clone(),
            outcome,
            text: report_text,
        };
        let is_active_ws = self.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str());
        if is_active_ws {
            self.staff.ws.map_worker_runs.insert(map_id.clone(), run);
        }
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let expected_session_id = is_active_ws
            .then(|| {
                self.staff
                    .ws
                    .session_meta
                    .as_ref()
                    .map(|m| m.session_id.clone())
            })
            .flatten();
        let epoch = self.staff.ws.slash.conversation_epoch;
        let bg_ws = ws_id.clone();
        let bg_map = map_id.clone();
        let work = cx.background_executor().spawn(async move {
            let sid = match expected_session_id {
                Some(sid) => sid,
                None => store.load_or_init_session(&bg_ws).ok()?.session_id,
            };
            let refreshed_map = store.load_map(&bg_ws, &bg_map).ok().flatten();
            let intent =
                refreshed_map
                    .as_ref()
                    .map(|m| norma::protocol::MessageIntent::AttachWish {
                        wish_id: m.wish_id.clone(),
                    });
            let record = store
                .append_message_if_session(&bg_ws, &sid, msg, intent, None)
                .ok()
                .flatten();
            let wishes = store.list_wishes_versioned(&bg_ws).ok();
            Some((record, refreshed_map, wishes))
        });
        cx.spawn(async move |app, cx| {
            let Some((record, refreshed_map, wishes)) = work.await else {
                return;
            };
            let _ = app.update(cx, |app, cx| {
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str()) {
                    return;
                }
                if !app.worker_event_current(&ws_id, &map_id, &run_id) {
                    return;
                }
                if let Some(w) = wishes {
                    app.staff.ws.apply_wishes_snapshot(w.wishes, w.version);
                }
                if let Some(map) = refreshed_map.filter(|map| {
                    app.staff
                        .ws
                        .maps
                        .get(&map_id)
                        .is_none_or(|current| current.revision <= map.revision)
                }) {
                    app.staff.ws.maps.insert(map.id.clone(), map);
                }
                if app.staff.ws.slash.conversation_epoch == epoch {
                    if let Some(rec) = record {
                        if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                            meta.last_message_seq = meta.last_message_seq.max(rec.seq);
                        }
                        app.staff.ws.messages.push(rec);
                        app.staff.ws.sync_list_count();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn project_query_json(
        &self,
        ws_id: &str,
        kind: norma::protocol::ProjectQueryKind,
        area_id: &str,
        cx: &gpui::App,
    ) -> serde_json::Value {
        use norma::protocol::ProjectQueryKind;
        use serde_json::json;
        let mut items = Vec::new();
        for area in
            self.desktop_workspace.areas.iter().filter(|a| {
                a.desktop_workspace_id == ws_id && (area_id.is_empty() || a.id == area_id)
            })
        {
            let Some(entity) = self
                .desktop_workspace
                .sessions
                .get(&(ws_id.to_owned(), area.id.clone()))
            else {
                continue;
            };
            let project = entity.read(cx);
            match kind {
                ProjectQueryKind::Agents => {
                    for a in project.agent_roster_for_provider() {
                        items.push(json!({
                            "area_id": area.id,
                            "project_name": area.display_name,
                            "name": a.name,
                            "profile": format!("{:?}", a.profile),
                            "enabled": a.enabled,
                            "busy": a.busy,
                            "running": a.active_node_id.is_some(),
                        }));
                    }
                }
                ProjectQueryKind::Approvals => {
                    for (id, t) in &project.brain.tracked {
                        items.push(json!({
                            "area_id": area.id,
                            "project_name": area.display_name,
                            "id": id,
                            "agent": t.agent,
                            "tool": t.subject.tool_name,
                            "escalated": t.escalated,
                        }));
                    }
                }
                ProjectQueryKind::Questions => {
                    for q in project.runtime.questions() {
                        items.push(json!({
                            "area_id": area.id,
                            "project_name": area.display_name,
                            "question": q,
                        }));
                    }
                }
            }
        }
        let field = match kind {
            ProjectQueryKind::Agents => "agents",
            ProjectQueryKind::Approvals => "approvals",
            ProjectQueryKind::Questions => "questions",
        };
        json!({ field: items })
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/map_worker_background_tests.rs"]
mod tests;
