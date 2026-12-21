//! 推进图唯一 ACP Worker 的 UI 事件消费泵与 D11 标准 Subagent 回合交卷唤醒逻辑。

use super::map_worker_runtime::MapWorkerUiEvent;
use super::*;
use crate::app::staff::workspace_state::{PendingMapWorkerPermission, PendingMapWorkerQuestion};
use brain::acp::worker_hosts::{WorkerPermissionReply, WorkerQuestionReply};
use norma::protocol::{MapWorkerRun, MapWorkerStatus, ReplyTrigger, TaskMessage, WorkerOutcome};

struct WorkerTurnReport {
    ws_id: String,
    map_id: String,
    run: MapWorkerRun,
    summary: String,
    error: Option<String>,
    leftover_running_nodes: Vec<String>,
}

impl MultisoulApp {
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
                        if !app.worker_event_current(&ws_id, &map_id, &run_id) {
                            return;
                        }
                        app.handle_map_worker_ui_event(event, cx);
                        // 同一次 GPUI 更新内的 notify 会合并，保持权限、提问和执行记录的到达顺序。
                        for _ in 1..64 {
                            let Ok(event) = ui_rx.try_recv() else { break };
                            app.handle_map_worker_ui_event(event, cx);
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
            MapWorkerUiEvent::RunUpdated { ws_id, run } => {
                if self.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str()) {
                    self.staff
                        .ws
                        .map_worker_runs
                        .insert(run.map_id.clone(), run);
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
                if self.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str()) {
                    let map_title = self
                        .staff
                        .ws
                        .maps
                        .get(&request.map_id)
                        .map(|m| m.destination_summary.clone())
                        .unwrap_or_else(|| request.map_id.clone());
                    if let Some(run) = self.staff.ws.map_worker_runs.get_mut(&request.map_id) {
                        run.status = MapWorkerStatus::WaitingPermission;
                    }
                    self.staff
                        .ws
                        .pending_worker_permissions
                        .push(PendingMapWorkerPermission {
                            request_id: request.request_id,
                            map_id: request.map_id,
                            map_title,
                            tool: request.tool,
                            summary: request.summary,
                            reason: request.reason,
                            reply_tx,
                        });
                    cx.notify();
                } else {
                    tracing::warn!(%ws_id, map_id = %request.map_id, tool = %request.tool, "map worker permission rejected because workspace is inactive");
                    let _ = reply_tx.send(WorkerPermissionReply { allowed: false });
                }
            }
            MapWorkerUiEvent::QuestionRequested {
                ws_id,
                request,
                reply_tx,
            } => {
                if self.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str()) {
                    let map_title = self
                        .staff
                        .ws
                        .maps
                        .get(&request.map_id)
                        .map(|m| m.destination_summary.clone())
                        .unwrap_or_else(|| request.map_id.clone());
                    if let Some(run) = self.staff.ws.map_worker_runs.get_mut(&request.map_id) {
                        run.status = MapWorkerStatus::WaitingQuestion;
                    }
                    self.staff
                        .ws
                        .pending_worker_questions
                        .push(PendingMapWorkerQuestion {
                            question_id: request.question_id,
                            map_id: request.map_id,
                            map_title,
                            items: request.items,
                            selected: std::collections::BTreeMap::new(),
                            reply_tx,
                        });
                    cx.notify();
                } else {
                    tracing::warn!(%ws_id, map_id = %request.map_id, "map worker question declined because workspace is inactive");
                    let _ = reply_tx.send(WorkerQuestionReply { answers: None });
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
        } else {
            WorkerOutcome::Succeeded
        };
        let mut report_text = format!("[推进图 `{map_id}` ACP Worker（{}）回合交卷]", run.backend);
        if !leftover_running_nodes.is_empty() {
            report_text.push_str(&format!(
                "\n注意：Worker 结束时仍有未结算的 running 节点：{}（请核对后补标 done/failed 或续推）。",
                leftover_running_nodes.join(", ")
            ));
        }
        if let Some(reason) = run.pause_reason.as_deref().filter(|s| !s.trim().is_empty()) {
            report_text.push_str(&format!("\n暂停原因：{reason}"));
        }
        if let Some(err) = error {
            tracing::warn!(%map_id, reason = %err, "map worker turn failed");
            report_text.push_str(&format!("\n错误：{err}"));
        } else if !summary.trim().is_empty() {
            report_text.push_str(&format!("\n摘要：{}", summary.trim()));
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
        let bg_ws = ws_id.clone();
        let bg_map = map_id.clone();
        let work = cx.background_executor().spawn(async move {
            let record = store.append_message(&bg_ws, msg, None, None).ok();
            let refreshed_map = store.load_map(&bg_ws, &bg_map).ok().flatten();
            (record, refreshed_map)
        });
        cx.spawn(async move |app, cx| {
            let (record, refreshed_map) = work.await;
            let _ = app.update(cx, |app, cx| {
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str()) {
                    return;
                }
                if !app.worker_event_current(&ws_id, &map_id, &run_id) {
                    return;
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
                if let Some(rec) = record {
                    if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                        meta.last_message_seq = meta.last_message_seq.max(rec.seq);
                    }
                    app.staff.ws.messages.push(rec);
                    app.staff.ws.sync_list_count();
                }
                app.start_workspace_staff_turn(ReplyTrigger::Event, cx);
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
