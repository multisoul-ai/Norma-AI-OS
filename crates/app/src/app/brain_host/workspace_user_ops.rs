//! 用户主权写操作：新建/勾选愿望（含在跑 Worker 二选一确认）、完成/排除/复原知识地图节点与手动软重置。

use super::workspace_map_ops::build_map_milestone;
use super::*;
use crate::app::staff::workspace_state::WishCompleteConfirm;
use brain::session_store::now_ms;
use norma::protocol::{Wish, WishCreator, WishOwner, WishStatus};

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
        let (bg_ws, bg_map, bg_node) = (ws_id.clone(), map_id, node_id);
        let is_exclude = matches!(action, UserMapNodeAction::Exclude(_));
        let work = cx.background_executor().spawn(async move {
            let res = match action {
                UserMapNodeAction::Complete(summary) => {
                    store.user_complete_map_node(&bg_ws, &bg_map, &bg_node, summary)
                }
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
                        app.staff
                            .ws
                            .mark_nodes_highlighted(&map.id, &receipt.changed_node_ids);
                        app.staff.ws.maps.insert(map.id.clone(), map);
                        if let Some(m) = milestone {
                            app.staff.ws.decisions.insert(0, m);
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
}
