//! 工作空间级常驻幕僚宿主直派/续派通道、休眠项目懒加载续派与单 Worker 复用。

use super::*;
use crate::app::staff::workspace_state::NodeDispatchConfirm;
use brain::knowledge_map::{bind_worker, validate_dispatchable};
use brain::session_store::now_ms;
use norma::protocol::{
    DecisionActor, DecisionKind, DecisionRecord, DecisionState, MapNodeRef, Worker, WorkerPhase,
};

/// 工作空间派发或复用已有 Worker 后的结构化回执。
#[derive(Clone, Debug)]
pub(crate) struct WorkspaceDispatchOutcome {
    pub status: &'static str,
    pub card_id: Option<u64>,
    pub dispatch_id: String,
    pub reused: bool,
}

struct RecordedDispatch<'a> {
    ws_id: &'a str,
    req: &'a NodeDispatchConfirm,
    card_id: u64,
    dispatch_id: &'a str,
    agent_name: &'a str,
    engine: &'a str,
    reused: bool,
}

impl MultisoulApp {
    /// 宿主直派通道（SPEC §5.4）：节点轻量确认框直接派发 Worker 并绑定 `MapNode`；
    /// 目标项目处于休眠态时先触发懒加载，加载就绪后自动续派。
    pub(crate) fn dispatch_workspace_node_directly(
        &mut self,
        req: NodeDispatchConfirm,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.staff.ws.node_dispatch_confirm = None;
        if let Err(err) = self.dispatch_or_reuse_workspace_worker(req, Some(window), cx) {
            self.staff.error = Some(crate::app::staff::error_message(err));
            cx.notify();
        }
    }

    /// 统一的工作空间派发/复用入口：支持自动续推、提案采纳、手动直派及单 Worker 跨任务复用。
    pub(crate) fn dispatch_or_reuse_workspace_worker(
        &mut self,
        req: NodeDispatchConfirm,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) -> Result<WorkspaceDispatchOutcome, String> {
        let ws_id = self
            .desktop_workspace
            .active_id
            .clone()
            .ok_or_else(|| "island.staff_no_workspace".to_owned())?;
        if self.staff.ws.is_map_wish_archived(&req.map_id) {
            return Err("map.not_found".into());
        }
        if !req.map_id.is_empty() && !req.node_id.is_empty() {
            if let Some(map) = self.staff.ws.maps.get(&req.map_id) {
                validate_dispatchable(map, &req.node_id).map_err(|e| e.code.to_owned())?;
            }
        }
        let key = (ws_id.clone(), req.area_id.clone());
        let Some(project) = self.desktop_workspace.sessions.get(&key).cloned() else {
            if self
                .workspace_area_catalog()
                .name_of(&req.area_id)
                .is_none()
            {
                return Err("map.invalid_area".to_owned());
            }
            self.staff.ws.pending_dispatch_after_load.push(req.clone());
            if let Some(win) = window {
                self.ensure_desktop_area_session(req.area_id, win, cx);
            }
            cx.notify();
            return Ok(WorkspaceDispatchOutcome {
                status: "queued_loading",
                card_id: None,
                dispatch_id: String::new(),
                reused: false,
            });
        };

        // 优先尝试单 Worker 复用：若指定 `--worker <dispatch_id>` 且对应卡片仍在同项目空闲存活，直接改绑续派。
        if let Some(prev_dispatch) = req.reuse_worker_dispatch_id.as_deref() {
            if let Some(card_id) = self.find_reusable_card_for_dispatch(&req.area_id, prev_dispatch)
            {
                if let Some(outcome) =
                    self.try_reuse_workspace_worker(&ws_id, &req, &project, card_id, cx)
                {
                    return Ok(outcome);
                }
            }
        }

        // 新建 Worker 卡片并预热 SharedContext，避免首帧 `context_state_unavailable` 导致投递静默失败。
        let dispatch_id = uuid::Uuid::new_v4().to_string();
        let req_prompt = req.prompt.clone();
        let prepared = project.update(cx, |project, cx| {
            let entry = project.resolve_staff_entry(&req.agent)?;
            let ctx_svc = project.shared_context_service().ok();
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
            Ok::<_, String>((
                card_id,
                entry.name,
                format!("{:?}", entry.profile),
                launch,
                ctx_svc,
            ))
        });
        let (card_id, agent_name, engine, launch, ctx_svc) = prepared?;
        let bg_project = project.clone();
        let bg_dispatch = dispatch_id.clone();
        let run_id = launch.run_id().to_owned();
        cx.spawn(async move |app, cx| {
            let spawned = cx
                .background_executor()
                .spawn(async move { launch.spawn() })
                .await;
            if let Some(svc) = ctx_svc {
                let _ = svc.snapshot().await;
            }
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

        self.record_workspace_worker_dispatch(
            RecordedDispatch {
                ws_id: &ws_id,
                req: &req,
                card_id,
                dispatch_id: &dispatch_id,
                agent_name: &agent_name,
                engine: &engine,
                reused: false,
            },
            cx,
        );
        Ok(WorkspaceDispatchOutcome {
            status: "starting",
            card_id: Some(card_id),
            dispatch_id,
            reused: false,
        })
    }

    fn find_reusable_card_for_dispatch(&self, area_id: &str, prev_dispatch: &str) -> Option<u64> {
        if let Some(meta) = self.staff.ws.session_meta.as_ref() {
            if let Some(card_id) = meta.active_workers.iter().find_map(|w| {
                (w.dispatch_id == prev_dispatch && w.area_id.as_deref() == Some(area_id))
                    .then_some(w.card_id)
                    .flatten()
            }) {
                return Some(card_id);
            }
        }
        self.staff.ws.maps.values().find_map(|map| {
            map.nodes.iter().find_map(|n| {
                (n.dispatch_id.as_deref() == Some(prev_dispatch))
                    .then_some(n.card_ref.as_ref())
                    .flatten()
                    .and_then(|(a, card_id)| (a == area_id).then_some(*card_id))
            })
        })
    }

    fn try_reuse_workspace_worker(
        &mut self,
        ws_id: &str,
        req: &NodeDispatchConfirm,
        project: &gpui::Entity<MultisoulApp>,
        card_id: u64,
        cx: &mut Context<Self>,
    ) -> Option<WorkspaceDispatchOutcome> {
        let new_dispatch_id = uuid::Uuid::new_v4().to_string();
        let req_prompt = req.prompt.clone();
        let info = project.update(cx, |project, _cx| {
            project.runtime.document.node(card_id)?;
            if project.runtime.terminal_has_exited(card_id)
                || project.staff.clocks.contains_key(&card_id)
            {
                return None;
            }
            let busy = matches!(
                project.runtime.agent_task_state(card_id),
                Some(
                    AgentTaskState::Thinking
                        | AgentTaskState::RunningTool { .. }
                        | AgentTaskState::WaitingApproval { .. }
                        | AgentTaskState::WaitingQuestion
                )
            );
            if busy {
                return None;
            }
            project
                .runtime
                .rebind_staff_dispatch(card_id, new_dispatch_id.clone());
            let agent_name = project
                .agent_announcement_name(card_id)
                .unwrap_or_else(|| req.agent.clone());
            let engine = project
                .resolve_staff_entry(&req.agent)
                .map(|e| format!("{:?}", e.profile))
                .unwrap_or_else(|_| req.agent.clone());
            let ctx_svc = project.shared_context_service().ok();
            Some((agent_name, engine, ctx_svc))
        })?;
        let (agent_name, engine, ctx_svc) = info;
        let bg_project = project.clone();
        let bg_dispatch = new_dispatch_id.clone();
        cx.spawn(async move |app, cx| {
            if let Some(svc) = ctx_svc {
                let _ = svc.snapshot().await;
            }
            let delivered = bg_project.update(cx, |project, cx| {
                if project.runtime.document.node(card_id).is_none()
                    || project.runtime.terminal_has_exited(card_id)
                {
                    return false;
                }
                project.brain.own_prompts.remember(&req_prompt);
                project.arm_staff_delivery(card_id, bg_dispatch.clone(), req_prompt, true);
                project.tick_staff_workers(std::time::Instant::now(), cx);
                project.mark_canvas_dirty();
                project.mark_session_dirty();
                project.notify_staff(cx);
                true
            });
            if !delivered {
                let _ = app.update(cx, |app, cx| {
                    app.sync_workspace_worker_outcome(
                        &bg_dispatch,
                        Outcome::Failed,
                        "staff.worker_card_gone",
                        cx,
                    );
                });
            }
        })
        .detach();

        self.record_workspace_worker_dispatch(
            RecordedDispatch {
                ws_id,
                req,
                card_id,
                dispatch_id: &new_dispatch_id,
                agent_name: &agent_name,
                engine: &engine,
                reused: true,
            },
            cx,
        );
        Some(WorkspaceDispatchOutcome {
            status: "continued",
            card_id: Some(card_id),
            dispatch_id: new_dispatch_id,
            reused: true,
        })
    }

    fn record_workspace_worker_dispatch(
        &mut self,
        rec: RecordedDispatch<'_>,
        cx: &mut Context<Self>,
    ) {
        let project_name = self
            .workspace_area_catalog()
            .name_of(&rec.req.area_id)
            .unwrap_or(&rec.req.area_id)
            .to_owned();
        let map_ref =
            (!rec.req.map_id.is_empty() && !rec.req.node_id.is_empty()).then(|| MapNodeRef {
                map_id: rec.req.map_id.clone(),
                node_id: rec.req.node_id.clone(),
            });
        let updated_meta = self.staff.ws.session_meta.as_mut().map(|meta| {
            meta.active_workers.retain(|w| {
                !(w.card_id == Some(rec.card_id)
                    && w.area_id.as_deref() == Some(rec.req.area_id.as_str()))
            });
            let mut w = Worker::new(
                rec.agent_name,
                rec.engine,
                &rec.req.node_title,
                rec.card_id,
                rec.dispatch_id,
            );
            w.phase = WorkerPhase::Spawning;
            w.launch_prompt = rec.req.prompt.clone();
            w.reused = rec.reused;
            w.area_id = Some(rec.req.area_id.clone());
            w.project_name_snapshot = Some(project_name.clone());
            w.map_ref = map_ref.clone();
            meta.active_workers.push(w);
            meta.updated_at_ms = now_ms();
            meta.clone()
        });
        let updated_map = if !rec.req.map_id.is_empty() && !rec.req.node_id.is_empty() {
            self.staff.ws.maps.get_mut(&rec.req.map_id).map(|map| {
                let _ = bind_worker(
                    map,
                    &rec.req.node_id,
                    rec.req.area_id.clone(),
                    rec.card_id,
                    rec.dispatch_id.to_owned(),
                    None,
                    now_ms(),
                );
                map.clone()
            })
        } else {
            None
        };
        let decision = DecisionRecord {
            id: format!("dec-{}", uuid::Uuid::new_v4().simple()),
            at_ms: now_ms(),
            desktop_workspace_id: rec.ws_id.to_owned(),
            kind: if rec.req.autonomous {
                DecisionKind::AutoDispatch
            } else {
                DecisionKind::ProposalAdopted
            },
            actor: if rec.req.autonomous {
                DecisionActor::Staff
            } else {
                DecisionActor::User
            },
            state: DecisionState::Resolved,
            area_id: Some(rec.req.area_id.clone()),
            project_name,
            title: if rec.reused {
                ui::i18n::format(
                    "staff.decisions.dispatch_reused",
                    &[
                        ("agent", rec.agent_name.to_owned()),
                        ("title", rec.req.node_title.clone()),
                    ],
                )
            } else {
                ui::i18n::format(
                    "staff.decisions.dispatch_assigned",
                    &[
                        ("agent", rec.agent_name.to_owned()),
                        ("title", rec.req.node_title.clone()),
                    ],
                )
            },
            detail: rec.req.prompt.chars().take(120).collect(),
            card_id: Some(rec.card_id),
            dispatch_id: Some(rec.dispatch_id.to_owned()),
            map_ref,
            target_ref: None,
            anchor_message_seq: None,
            autonomous: rec.req.autonomous,
            policy_key: rec
                .req
                .autonomous
                .then(|| format!("area:{}&agent:{}", rec.req.area_id, rec.agent_name)),
        };
        self.staff.ws.decisions.insert(0, decision.clone());
        if let Some(store) = self.workspace_session_store() {
            let bg_ws = rec.ws_id.to_owned();
            cx.background_executor()
                .spawn(async move {
                    if let Some(meta) = updated_meta {
                        let _ = store.save_session(&meta);
                    }
                    if let Some(map) = updated_map {
                        let _ = store.save_map(&bg_ws, &map);
                    }
                    let _ = store.append_decision(&decision);
                })
                .detach();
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
}
