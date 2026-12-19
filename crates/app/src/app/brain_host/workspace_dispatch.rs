//! 工作空间级常驻幕僚宿主直派通道、休眠项目懒加载续派、Worker→MapNode 同步与永久决策镜像。

use super::*;
use crate::app::staff::workspace_state::NodeDispatchConfirm;
use brain::knowledge_map::{
    bind_worker, clear_worker_question, mark_worker_failed, mark_worker_finished_pending_review,
    set_worker_question, validate_dispatchable,
};
use brain::session_store::now_ms;
use norma::protocol::{
    DecisionActor, DecisionKind, DecisionRecord, DecisionState, MapNodeRef, ReplyTrigger,
};

impl MultisoulApp {
    /// 宿主直派通道（SPEC §5.4）：节点轻量确认框或提案卡「采用」直接派发 Worker 并绑定 `MapNode`；
    /// 目标项目处于休眠态时先触发懒加载，加载就绪后自动续派。
    pub(crate) fn dispatch_workspace_node_directly(
        &mut self,
        req: NodeDispatchConfirm,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.staff.ws.node_dispatch_confirm = None;
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        if let Some(map) = self.staff.ws.maps.get(&req.map_id) {
            if let Err(err) = validate_dispatchable(map, &req.node_id) {
                self.staff.error = Some(crate::app::staff::error_message(err.code));
                cx.notify();
                return;
            }
        }
        let key = (ws_id.clone(), req.area_id.clone());
        let Some(project) = self.desktop_workspace.sessions.get(&key).cloned() else {
            // D18：目标项目未加载时自动触发后台懒加载，并暂存待派请求。
            self.staff.ws.pending_dispatch_after_load.push(req.clone());
            self.ensure_desktop_area_session(req.area_id, window, cx);
            cx.notify();
            return;
        };
        let dispatch_id = uuid::Uuid::new_v4().to_string();
        let req_prompt = req.prompt.clone();
        let prepared = project.update(cx, |project, cx| {
            let entry = project.resolve_staff_entry(&req.agent)?;
            let area = project.mobile_canvas_area(None);
            let zoom = project.runtime.document.viewport.zoom;
            let bounds = project.next_tiled_node_bounds_for_area(area, zoom);
            let profile =
                crate::app::agent_runtime::command_support::canvas_agent_profile(entry.profile);
            let card_id = project.runtime.create_staff_worker(
                profile,
                entry.name.clone(),
                bounds,
                dispatch_id.clone(),
            );
            if let Some(model) = req.model.clone() {
                project.runtime.set_staff_model(card_id, model);
            }
            project.apply_layout_for_new_node_for_area(card_id, area, zoom);
            let launch = project
                .runtime
                .prepare_native_agent_terminal(card_id, 80, 24)
                .map_err(|error| error.to_string())?;
            project.mark_canvas_dirty();
            project.mark_session_dirty();
            cx.notify();
            Ok::<_, String>((card_id, entry.name, launch))
        });
        let (card_id, agent_name, launch) = match prepared {
            Ok(triple) => triple,
            Err(error) => {
                self.staff.error = Some(crate::app::staff::error_message(error));
                cx.notify();
                return;
            }
        };
        let bg_project = project.clone();
        let bg_dispatch = dispatch_id.clone();
        let run_id = launch.run_id().to_owned();
        cx.spawn(async move |app, cx| {
            let spawned = cx
                .background_executor()
                .spawn(async move { launch.spawn() })
                .await;
            let finish = bg_project.update(cx, |project, cx| {
                let live = spawned.and_then(|p| p.into_live());
                project
                    .runtime
                    .complete_native_agent_terminal(card_id, &run_id, live)
                    .map_err(|e| e.to_string())?;
                project.brain.own_prompts.remember(&req_prompt);
                project.arm_staff_delivery(card_id, bg_dispatch.clone(), req_prompt, false);
                project.tick_staff_workers(std::time::Instant::now(), cx);
                project.mark_canvas_dirty();
                project.mark_session_dirty();
                project.notify_staff(cx);
                Ok::<(), String>(())
            });
            if let Err(err) = finish {
                let _ = app.update(cx, |app, cx| {
                    app.sync_workspace_worker_outcome(&bg_dispatch, Outcome::Failed, &err, cx);
                });
            }
        })
        .detach();
        let project_name = self
            .workspace_area_catalog()
            .name_of(&req.area_id)
            .unwrap_or(&req.area_id)
            .to_owned();
        if let Some(map) = self.staff.ws.maps.get_mut(&req.map_id) {
            let _ = bind_worker(
                map,
                &req.node_id,
                req.area_id.clone(),
                card_id,
                dispatch_id.clone(),
                None,
                now_ms(),
            );
            let updated_map = map.clone();
            let decision = DecisionRecord {
                id: format!("dec-{}", uuid::Uuid::new_v4().simple()),
                at_ms: now_ms(),
                desktop_workspace_id: ws_id.clone(),
                kind: DecisionKind::ProposalAdopted,
                actor: DecisionActor::User,
                state: DecisionState::Resolved,
                area_id: Some(req.area_id.clone()),
                project_name,
                title: format!("派给 {agent_name} · {}", req.node_title),
                detail: req.prompt.chars().take(120).collect(),
                card_id: Some(card_id),
                dispatch_id: Some(dispatch_id),
                map_ref: Some(MapNodeRef {
                    map_id: req.map_id.clone(),
                    node_id: req.node_id.clone(),
                }),
                target_ref: None,
                anchor_message_seq: None,
                autonomous: false,
                policy_key: None,
            };
            self.staff.ws.decisions.insert(0, decision.clone());
            if let Some(store) = self.workspace_session_store() {
                cx.background_executor()
                    .spawn(async move {
                        let _ = store.save_map(&ws_id, &updated_map);
                        let _ = store.append_decision(&decision);
                    })
                    .detach();
            }
        }
        cx.notify();
    }

    /// 休眠项目完成后台加载后，自动续派排队等待该项目的直派请求（D18）。
    pub(crate) fn flush_pending_workspace_dispatches(
        &mut self,
        area_id: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let mut ready = Vec::new();
        let mut remaining = Vec::new();
        for req in std::mem::take(&mut self.staff.ws.pending_dispatch_after_load) {
            if req.area_id == area_id {
                ready.push(req);
            } else {
                remaining.push(req);
            }
        }
        self.staff.ws.pending_dispatch_after_load = remaining;
        for req in ready {
            self.dispatch_workspace_node_directly(req, window, cx);
        }
    }

    /// Worker 运行态事件同步到知识地图（D23/D29：`FinishedPendingReview` 待验收唤醒幕僚、`Failed` 标红、`WaitingHitl` 挂问题）。
    pub(crate) fn sync_workspace_worker_outcome(
        &mut self,
        dispatch_id: &str,
        outcome: Outcome,
        reason: &str,
        cx: &mut Context<Self>,
    ) {
        if self.desktop_host.is_some() {
            if let Some(host) = self.desktop_host.as_ref().and_then(|w| w.upgrade()) {
                let d = dispatch_id.to_owned();
                let r = reason.to_owned();
                host.update(cx, |host, cx| {
                    host.sync_workspace_worker_outcome(&d, outcome, &r, cx);
                });
            }
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let mut changed_maps = Vec::new();
        let mut wake_staff = false;
        for map in self.staff.ws.maps.values_mut() {
            let target_id = map
                .nodes
                .iter()
                .find(|n| n.dispatch_id.as_deref() == Some(dispatch_id))
                .map(|n| n.id.clone());
            let Some(node_id) = target_id else { continue };
            let updated = match outcome {
                Outcome::Succeeded => {
                    wake_staff = true;
                    mark_worker_finished_pending_review(map, &node_id, now_ms()).is_ok()
                }
                Outcome::Failed | Outcome::Interrupted => {
                    wake_staff = true;
                    mark_worker_failed(map, &node_id, reason.to_owned(), now_ms()).is_ok()
                }
            };
            if updated {
                changed_maps.push(map.clone());
            }
        }
        if !changed_maps.is_empty() {
            if let Some(store) = self.workspace_session_store() {
                let bg_ws = ws_id.clone();
                cx.background_executor()
                    .spawn(async move {
                        for map in changed_maps {
                            let _ = store.save_map(&bg_ws, &map);
                        }
                    })
                    .detach();
            }
            if wake_staff {
                self.start_workspace_staff_turn(ReplyTrigger::Event, cx);
            }
            cx.notify();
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
        if self.desktop_host.is_some() {
            if let Some(host) = self.desktop_host.as_ref().and_then(|w| w.upgrade()) {
                let d = dispatch_id.map(str::to_owned);
                let q = question_id.to_owned();
                let s = answered_summary.clone();
                host.update(cx, |host, cx| {
                    host.sync_workspace_worker_question(d.as_deref(), &q, s, cx);
                });
            }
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
        if self.desktop_host.is_some() {
            if let Some(host) = self.desktop_host.as_ref().and_then(|w| w.upgrade()) {
                let rec = record.clone();
                host.update(cx, |host, cx| host.mirror_workspace_decision(rec, cx));
            }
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
