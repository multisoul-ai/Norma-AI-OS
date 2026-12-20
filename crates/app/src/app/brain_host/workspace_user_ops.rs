//! 用户主权写操作：新建/勾选愿望（含在跑 Worker 二选一确认）、完成/排除/复原知识地图节点与手动软重置。

use super::workspace_map_ops::build_map_milestone;
use super::*;
use crate::app::staff::workspace_state::{NodeDispatchConfirm, WishCompleteConfirm};
use brain::knowledge_map::clear_proposal;
use brain::session_store::now_ms;
use norma::protocol::{
    DecisionActor, DecisionKind, DecisionRecord, DecisionState, MapNodeRef, MessageIntent, Wish,
    WishCreator, WishOwner, WishStatus,
};
use ui::i18n::format as tf;

pub(crate) enum UserMapNodeAction {
    Complete(Option<String>),
    Exclude(Option<String>),
    Restore,
}

impl MultisoulApp {
    pub(crate) fn user_create_wish(
        &mut self,
        title: String,
        owner: WishOwner,
        area_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let title = title.trim().to_owned();
        if title.is_empty() {
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let project_name = area_id
            .as_deref()
            .and_then(|id| self.workspace_area_catalog().name_of(id).map(str::to_owned));
        let now = now_ms();
        let wish = Wish {
            id: format!("w-{}", uuid::Uuid::new_v4().simple()),
            title,
            note: None,
            owner,
            created_by: WishCreator::User,
            area_id,
            project_name_snapshot: project_name,
            status: WishStatus::Open,
            map_id: None,
            created_at_ms: now,
            updated_at_ms: now,
        };
        self.staff.ws.wishes.insert(0, wish.clone());
        self.staff.ws.focused_wish_id = Some(wish.id.clone());
        self.staff.ws.focused_map_id = None;
        let wishes = self.staff.ws.wishes.clone();
        cx.background_executor()
            .spawn(async move {
                let _ = store.save_wishes(&ws_id, &wishes);
            })
            .detach();
        cx.notify();
    }

    pub(crate) fn user_request_toggle_wish(&mut self, wish_id: String, cx: &mut Context<Self>) {
        let Some(wish) = self.staff.ws.wishes.iter().find(|w| w.id == wish_id) else {
            return;
        };
        if wish.status == WishStatus::Done {
            self.user_set_wish_status(&wish_id, WishStatus::Open, false, cx);
            return;
        }
        let active = self.staff.ws.active_workers_for_wish(&wish_id);
        if !active.is_empty() {
            self.staff.ws.wish_complete_confirm = Some(WishCompleteConfirm {
                wish_id,
                wish_title: wish.title.clone(),
                running_workers: active.len(),
            });
            cx.notify();
            return;
        }
        self.user_set_wish_status(&wish_id, WishStatus::Done, false, cx);
    }

    pub(crate) fn user_set_wish_status(
        &mut self,
        wish_id: &str,
        status: WishStatus,
        stop_workers: bool,
        cx: &mut Context<Self>,
    ) {
        self.staff.ws.wish_complete_confirm = None;
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        if stop_workers {
            for (area_id, _dispatch, card_id) in self.staff.ws.active_workers_for_wish(wish_id) {
                if let Some(session) = self
                    .desktop_workspace
                    .sessions
                    .get(&(ws_id.clone(), area_id))
                    .cloned()
                {
                    session.update(cx, |app, _| app.interrupt_agent_by_user(card_id));
                }
            }
        }
        if let Some(wish) = self.staff.ws.wishes.iter_mut().find(|w| w.id == wish_id) {
            wish.status = status;
            wish.updated_at_ms = now_ms();
        }
        if let Some(store) = self.workspace_session_store() {
            let wishes = self.staff.ws.wishes.clone();
            cx.background_executor()
                .spawn(async move {
                    let _ = store.save_wishes(&ws_id, &wishes);
                })
                .detach();
        }
        cx.notify();
    }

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
                        let should_continue = is_complete
                            && map.execution_approved
                            && map.nodes.iter().any(|n| {
                                n.actor == norma::protocol::NodeActor::Ai
                                    && n.category != norma::protocol::MapNodeCategory::Fog
                                    && n.category != norma::protocol::MapNodeCategory::Destination
                                    && n.status == norma::protocol::NodeStatus::Ready
                            });
                        app.staff
                            .ws
                            .mark_nodes_highlighted(&map.id, &receipt.changed_node_ids);
                        app.staff.ws.maps.insert(map.id.clone(), map);
                        if let Some(m) = milestone {
                            app.staff.ws.decisions.insert(0, m);
                        }
                        if should_continue {
                            app.start_workspace_staff_turn(
                                norma::protocol::ReplyTrigger::Event,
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

    /// 用户在建图决策卡上点击「同意并持续推进」：解锁持续自动推进并立刻唤醒幕僚派发前沿 AI 节点。
    pub(crate) fn user_approve_map_execution(
        &mut self,
        wish_id: String,
        map_id: String,
        default_agent: String,
        cx: &mut Context<Self>,
    ) {
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let agent = if default_agent.trim().is_empty() {
            "claude".to_owned()
        } else {
            default_agent
        };
        let (updated_map, area_id, title_snapshot) = match self.staff.ws.maps.get_mut(&map_id) {
            Some(map) => {
                map.execution_approved = true;
                map.default_agent = Some(agent.clone());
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
        self.staff.ws.decisions.insert(0, decision.clone());
        if let Some(store) = self.workspace_session_store() {
            let bg_ws = ws_id.clone();
            cx.background_executor()
                .spawn(async move {
                    let _ = store.save_map(&bg_ws, &updated_map);
                    let _ = store.append_decision(&decision);
                })
                .detach();
        }
        let msg = tf(
            "staff.card.approve_user_message",
            &[("agent", agent.clone())],
        );
        self.send_workspace_staff_message(
            msg,
            Some(MessageIntent::ApproveMap {
                wish_id,
                map_id,
                default_agent: Some(agent),
            }),
            area_id,
            cx,
        );
    }

    /// 用户在聊天决策卡上采用单条工作空间提案（支持改选智能体类型）。
    pub(crate) fn user_adopt_workspace_proposal(
        &mut self,
        proposal_id: u64,
        chosen_agent: Option<String>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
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
        let Some(area_id) = self.resolve_workspace_dispatch_area(
            proposal.area_id.as_deref(),
            proposal.map_ref.as_ref(),
            proposal.target_worker.as_deref(),
        ) else {
            self.staff.error = Some(crate::app::staff::error_message(
                "map.invalid_area".to_owned(),
            ));
            cx.notify();
            return;
        };
        let req = NodeDispatchConfirm {
            map_id: proposal
                .map_ref
                .as_ref()
                .map(|r| r.map_id.clone())
                .unwrap_or_default(),
            node_id: proposal
                .map_ref
                .as_ref()
                .map(|r| r.node_id.clone())
                .unwrap_or_default(),
            node_title: proposal.title.clone(),
            area_id,
            agent: proposal.agent.clone(),
            model: proposal.model.clone(),
            prompt: proposal.prompt.clone(),
            reuse_worker_dispatch_id: proposal.target_worker.clone(),
            autonomous: false,
        };
        match self.dispatch_or_reuse_workspace_worker(req, Some(window), cx) {
            Ok(out) => {
                let updated_meta = self.staff.ws.session_meta.as_mut().map(|meta| {
                    if let Some(p) = meta
                        .active_proposals
                        .iter_mut()
                        .find(|p| p.id == proposal_id)
                    {
                        p.dispatch_id = Some(if out.dispatch_id.is_empty() {
                            "queued".to_owned()
                        } else {
                            out.dispatch_id.clone()
                        });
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
