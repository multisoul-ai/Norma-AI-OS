//! 用户主权写操作：完成/排除/复原知识地图节点、手动软重置、目标批准与提案处理。

use super::workspace_map_ops::build_map_milestone;
use super::*;
use brain::knowledge_map::clear_proposal;
use brain::session_store::now_ms;
use norma::protocol::{DecisionActor, DecisionKind, DecisionRecord, DecisionState, MapNodeRef};
use ui::i18n::format as tf;

pub(crate) enum UserMapNodeAction {
    Complete(Option<String>),
    Exclude(Option<String>),
    Restore,
    Rework,
}

impl MultisoulApp {
    pub(crate) fn user_mutate_map_node(
        &mut self,
        map_id: String,
        node_id: String,
        action: UserMapNodeAction,
        cx: &mut Context<Self>,
    ) {
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let default_complete = self
            .staff
            .ws
            .maps
            .get(&map_id)
            .and_then(|m| m.nodes.iter().find(|n| n.id == node_id))
            .map(|n| {
                tf(
                    "staff.map.user_confirmed_default",
                    &[("title", n.title.clone())],
                )
            });
        let (bg_ws, bg_map, bg_node) = (ws_id.clone(), map_id, node_id);
        let is_complete = matches!(action, UserMapNodeAction::Complete(_));
        let is_rework = matches!(action, UserMapNodeAction::Rework);
        let is_exclude = matches!(action, UserMapNodeAction::Exclude(_));
        let work = cx.background_executor().spawn(async move {
            let res = match action {
                UserMapNodeAction::Complete(summary) => store.user_complete_map_node(
                    &bg_ws,
                    &bg_map,
                    &bg_node,
                    summary.or(default_complete),
                ),
                UserMapNodeAction::Exclude(reason) => {
                    store.user_exclude_map_node(&bg_ws, &bg_map, &bg_node, reason)
                }
                UserMapNodeAction::Rework => store.user_rework_map_node(&bg_ws, &bg_map, &bg_node),
                UserMapNodeAction::Restore => {
                    store.user_restore_map_node(&bg_ws, &bg_map, &bg_node)
                }
            };
            if let Ok((ref map, _)) = res {
                if is_exclude {
                    let mut milestone = build_map_milestone(
                        &bg_ws,
                        map,
                        "milestone:exclude",
                        format!("rev={}", map.revision),
                        None,
                    );
                    milestone.actor = norma::protocol::DecisionActor::User;
                    milestone.state = norma::protocol::DecisionState::Resolved;
                    milestone.autonomous = false;
                    let _ = store.append_decision(&milestone);
                    return res.map(|pair| (pair.0, pair.1, Some(milestone)));
                }
            }
            res.map(|pair| (pair.0, pair.1, None))
        });
        cx.spawn(async move |app, cx| {
            let result = work.await;
            let _ = app.update(cx, |app, cx| {
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str()) {
                    return;
                }
                match result {
                    Ok((map, receipt, milestone)) => {
                        if is_complete
                            && map.nodes.iter().any(|n| {
                                n.id == map.destination_id
                                    && n.status == norma::protocol::NodeStatus::Done
                            })
                        {
                            app.stop_and_release_map_worker(&map.id, cx);
                            if let Some(run) = app.staff.ws.map_worker_runs.get_mut(&map.id) {
                                run.status = norma::protocol::MapWorkerStatus::Completed;
                            }
                        }
                        let should_continue = (is_complete || is_rework)
                            && !app.worker_paused_by_user(&map.id)
                            && map.execution_approved
                            && brain::knowledge_map::has_actionable_ai_work(&map);
                        let continue_map_id = should_continue.then(|| map.id.clone());
                        app.staff
                            .ws
                            .mark_nodes_highlighted(&map.id, &receipt.changed_node_ids);
                        app.staff.ws.maps.insert(map.id.clone(), map);
                        if let Some(m) = milestone {
                            app.staff.ws.decisions.insert(0, m);
                        }
                        if let Some(mid) = continue_map_id {
                            let _ = app.send_map_worker_instruction(
                                mid,
                                "用户已完成人工关卡拍板，请继续推进推进图上所有新解锁的 AI 节点。"
                                    .to_owned(),
                                false,
                                None,
                                cx,
                            );
                        }
                    }
                    Err(err) => {
                        app.staff.error = Some(crate::app::staff::error_message(err.code));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn user_send_worker_instruction(
        &mut self,
        map_id: String,
        text: String,
        interrupt: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        use brain::acp::worker_scope::WorkerScope;
        let ws_id = self
            .desktop_workspace
            .active_id
            .as_deref()
            .ok_or("island.staff_no_workspace")?;
        let map = self.staff.ws.maps.get(&map_id).ok_or("map.not_found")?;
        let prior = map.worker_config.as_ref().and_then(|c| c.grant.as_ref());
        let mut old = WorkerScope::for_map(map);
        let goal = if old.read_only && WorkerScope::revokes(&text) {
            format!("只读。{text}")
        } else {
            text.clone()
        };
        let next = WorkerScope::confirmed(&map_id, &goal);
        old.repository = None;
        if next != old
            && (next.has_explicit_action()
                || next.read_only
                || WorkerScope::revokes(&text)
                || (old.read_only
                    && ["修复", "修改", "实现", "implement", "fix "]
                        .iter()
                        .any(|k| text.contains(k))))
        {
            let project_roots = prior
                .map(|g| g.project_roots.clone())
                .unwrap_or_else(|| self.map_project_roots(ws_id, map));
            self.stop_and_release_map_worker(&map_id, cx);
            let map = self.staff.ws.maps.get_mut(&map_id).ok_or("map.not_found")?;
            map.worker_config.get_or_insert_with(Default::default).grant =
                Some(norma::protocol::MapWorkerGrant {
                    repository: None,
                    confirmed_goal: goal,
                    restricted: Some(next.read_only || WorkerScope::revokes(&text)),
                    project_roots,
                    confirmed_at_ms: now_ms(),
                });
            self.start_or_resume_map_worker(
                map_id,
                super::map_worker_host::MapWorkerStartArgs {
                    prompt: Some(text),
                    ..Default::default()
                },
                cx,
            )?;
        } else {
            self.send_map_worker_instruction(map_id, text, interrupt, None, cx)?;
        }
        Ok(())
    }

    pub(crate) fn user_soft_reset_workspace_staff(&mut self, cx: &mut Context<Self>) {
        self.stop_workspace_staff_turn(cx);
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        self.staff.ws.prompt_cursor = None;
        let bg_ws = ws_id.clone();
        let work = cx
            .background_executor()
            .spawn(async move { store.soft_reset_session(&bg_ws) });
        cx.spawn(async move |app, cx| {
            if let Ok(meta) = work.await {
                let _ = app.update(cx, |app, cx| {
                    if app.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str()) {
                        app.staff.ws.session_meta = Some(meta);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// 用户在建图决策卡上点击「同意并持续推进」：持久化选定的 ACP 引擎/模型/思考强度并直接启动本推进图唯一 ACP Worker。
    pub(crate) fn user_approve_map_execution(
        &mut self,
        wish_id: String,
        map_id: String,
        default_agent: String,
        model: Option<String>,
        effort: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.staff.ws.is_map_wish_archived(&map_id) {
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        if self.brain.installed.is_none() {
            self.staff.error = Some(ui::i18n::message("island.staff_loading", &[]));
            cx.notify();
            return;
        }
        let agent = if default_agent.trim().is_empty() {
            "claude".to_owned()
        } else {
            default_agent
        };
        let Some(snapshot) = self.staff.ws.maps.get(&map_id) else {
            return;
        };
        if snapshot.wish_id != wish_id {
            return;
        }
        if snapshot.host_schedule.is_some() && agent != "claude" {
            self.staff.error = Some(ui::i18n::message("staff.map_worker.unsupported_host", &[]));
            cx.notify();
            return;
        }
        // 托管图以后台写入成功后返回的快照为准，启动失败时保留授权入口。
        let previous = snapshot.clone();
        let grant = norma::protocol::MapWorkerGrant {
            repository: None,
            confirmed_goal: snapshot.destination_summary.clone(),
            restricted: Some(false),
            project_roots: self.map_project_roots(&ws_id, snapshot),
            confirmed_at_ms: now_ms(),
        };
        let (updated_map, area_id, title_snapshot) = match self.staff.ws.maps.get_mut(&map_id) {
            Some(map) => {
                map.execution_approved = true;
                map.default_agent = Some(agent.clone());
                map.worker_config = Some(norma::protocol::MapWorkerConfig {
                    grant: Some(grant),
                    backend: agent.clone(),
                    model: model.clone(),
                    effort: effort.clone(),
                });
                map.updated_at_ms = now_ms();
                (
                    map.clone(),
                    map.area_id.clone(),
                    map.destination_summary.clone(),
                )
            }
            None => return,
        };
        let project_name = area_id
            .as_deref()
            .and_then(|id| self.workspace_area_catalog().name_of(id).map(str::to_owned))
            .unwrap_or_default();
        let decision = DecisionRecord {
            id: format!("dec-{}", uuid::Uuid::new_v4().simple()),
            at_ms: now_ms(),
            desktop_workspace_id: ws_id.clone(),
            kind: DecisionKind::ProposalAdopted,
            actor: DecisionActor::User,
            state: DecisionState::Resolved,
            area_id: area_id.clone(),
            project_name,
            title: tf(
                "staff.card.approve_decision_log",
                &[("agent", agent.clone()), ("goal", title_snapshot)],
            ),
            detail: String::new(),
            card_id: None,
            dispatch_id: None,
            map_ref: Some(MapNodeRef {
                map_id: map_id.clone(),
                node_id: updated_map.destination_id.clone(),
            }),
            target_ref: None,
            anchor_message_seq: None,
            autonomous: false,
            policy_key: None,
        };
        // 直接拉起本推进图唯一 ACP Worker；仅在无可用 ACP 后端时记录错误提示。
        let launched = self.start_or_resume_map_worker(
            map_id.clone(),
            super::map_worker_host::MapWorkerStartArgs {
                backend: Some(agent.clone()),
                model: model.clone(),
                effort: effort.clone(),
                ..Default::default()
            },
            cx,
        );
        if previous.host_schedule.is_some() || launched.is_err() {
            self.staff.ws.maps.insert(map_id.clone(), previous);
        }
        match launched {
            Ok(_) => {
                self.staff.ws.decisions.insert(0, decision.clone());
                if let Some(store) = self.workspace_session_store() {
                    cx.background_executor()
                        .spawn(async move {
                            let _ = store.append_decision(&decision);
                        })
                        .detach();
                }

                self.staff.ws.focused_wish_id = Some(wish_id);
                self.staff.ws.focused_map_id = Some(map_id);
                self.staff.ws.map_worker_drawer_open = true;
                cx.notify();
            }
            Err(err) => {
                self.staff.error = Some(crate::app::staff::error_message(err));
                cx.notify();
            }
        }
    }

    /// 用户在聊天决策卡上采用单条工作空间提案（支持改选智能体类型）。
    pub(crate) fn user_adopt_workspace_proposal(
        &mut self,
        proposal_id: u64,
        chosen_agent: Option<String>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.staff.ws.proposal_wish_archived(proposal_id) {
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        if self.brain.installed.is_none() {
            self.staff.error = Some(ui::i18n::message("island.staff_loading", &[]));
            cx.notify();
            return;
        }
        let Some(proposal) = self.staff.ws.session_meta.as_mut().and_then(|meta| {
            let p = meta
                .active_proposals
                .iter_mut()
                .find(|p| p.id == proposal_id)?;
            if p.dispatch_id.is_some() || p.ignored || p.superseded {
                return None;
            }
            if let Some(agent) = chosen_agent.filter(|a| !a.trim().is_empty()) {
                p.agent = agent;
            }
            p.approved = true;
            Some(p.clone())
        }) else {
            return;
        };
        let _ = window;
        let Some(mref) = proposal.map_ref.as_ref() else {
            self.staff.error = Some(crate::app::staff::error_message(
                "map.required_for_worker".to_owned(),
            ));
            cx.notify();
            return;
        };
        let backend_arg = (!proposal.agent.trim().is_empty()).then(|| proposal.agent.clone());
        match self.start_or_resume_map_worker(
            mref.map_id.clone(),
            super::map_worker_host::MapWorkerStartArgs {
                backend: backend_arg,
                model: proposal.model.clone(),
                focus_node_id: Some(mref.node_id.clone()),
                prompt: Some(proposal.prompt.clone()),
                ..Default::default()
            },
            cx,
        ) {
            Ok((_status, run_id)) => {
                let updated_meta = self.staff.ws.session_meta.as_mut().map(|meta| {
                    if let Some(p) = meta
                        .active_proposals
                        .iter_mut()
                        .find(|p| p.id == proposal_id)
                    {
                        p.dispatch_id = Some(run_id.clone());
                    }
                    meta.updated_at_ms = now_ms();
                    meta.clone()
                });
                let target = format!("proposal:{proposal_id}");
                for d in &mut self.staff.ws.decisions {
                    if d.target_ref.as_deref() == Some(target.as_str()) {
                        d.state = DecisionState::Resolved;
                    }
                }
                if let Some(store) = self.workspace_session_store() {
                    cx.background_executor()
                        .spawn(async move {
                            if let Some(meta) = updated_meta {
                                let _ = store.save_session(&meta);
                            }
                            let _ = store.resolve_decision_target(
                                &ws_id,
                                &target,
                                DecisionState::Resolved,
                            );
                        })
                        .detach();
                }
                cx.notify();
            }
            Err(err) => {
                self.staff.error = Some(crate::app::staff::error_message(err));
                cx.notify();
            }
        }
    }

    /// 用户忽略单条工作空间提案，并同步清理关联地图节点上的挂接标记。
    pub(crate) fn user_ignore_workspace_proposal(
        &mut self,
        proposal_id: u64,
        cx: &mut Context<Self>,
    ) {
        if self.staff.ws.proposal_wish_archived(proposal_id) {
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let updated_meta = self.staff.ws.session_meta.as_mut().map(|meta| {
            if let Some(p) = meta
                .active_proposals
                .iter_mut()
                .find(|p| p.id == proposal_id)
            {
                p.ignored = true;
            }
            meta.updated_at_ms = now_ms();
            meta.clone()
        });
        let mut changed_maps = Vec::new();
        for map in self.staff.ws.maps.values_mut() {
            if clear_proposal(map, proposal_id, now_ms()).is_some() {
                changed_maps.push(map.clone());
            }
        }
        let target = format!("proposal:{proposal_id}");
        for d in &mut self.staff.ws.decisions {
            if d.target_ref.as_deref() == Some(target.as_str()) {
                d.state = DecisionState::Resolved;
            }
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
                    let _ = store.resolve_decision_target(&ws_id, &target, DecisionState::Resolved);
                })
                .detach();
        }
        cx.notify();
    }
}
