//! 用户撤权和暂停必须抢在幕僚排队、跨线程回调和下一次工具调用之前生效。
use super::*;
use brain::acp::worker_scope::WorkerScope;
use brain::lane::map_worker_continuation::{PAUSE_REASON_REVIEW, PAUSE_REASON_USER};
use norma::protocol::{MapWorkerStatus, MessageIntent};

use crate::app::staff::workspace_state::WishCompleteConfirm;
use norma::protocol::WishStatus;
impl MultisoulApp {
    pub(super) fn resume_interrupted_reviews(&mut self, ws: &str, cx: &mut Context<Self>) {
        if self.brain.installed.is_none() {
            return;
        }
        let ids: Vec<_> = self
            .staff
            .ws
            .maps
            .values()
            .filter(|m| {
                m.host_schedule.as_ref().is_some_and(|s| {
                    s.version == 1
                        && s.control == norma::protocol::HostControl::Enabled
                        && s.attempt.as_ref().is_some_and(|a| {
                            a.stage == norma::protocol::HostStage::Review
                                && a.reviews < 2
                                && !a.evidence.is_empty()
                                && a.snapshot != a.baseline
                                && a.review_id.is_none()
                        })
                }) && super::map_worker_runtime::active_run_id(ws, &m.id).is_none()
            })
            .map(|m| m.id.clone())
            .collect();
        for id in ids {
            if let Err(err) = self.start_or_resume_map_worker(id, Default::default(), cx) {
                self.staff.error = Some(crate::app::staff::error_message(err));
            }
        }
    }

    pub(crate) fn user_request_toggle_wish(&mut self, wish_id: String, cx: &mut Context<Self>) {
        let Some(wish) = self
            .staff
            .ws
            .wishes
            .iter()
            .find(|w| w.id == wish_id && w.status != WishStatus::Archived)
        else {
            return;
        };
        if wish.status == WishStatus::Done {
            self.user_set_wish_status(&wish_id, WishStatus::Open, false, cx);
            return;
        }
        let active = self.staff.ws.active_workers_for_wish(&wish_id);
        let worker_active = self.staff.ws.wish_has_map_work(wish);
        if !active.is_empty() || worker_active {
            self.staff.ws.wish_complete_confirm = Some(WishCompleteConfirm {
                wish_id,
                wish_title: wish.title.clone(),
                running_workers: active.len() + usize::from(worker_active),
            });
            cx.notify();
            return;
        }
        self.user_set_wish_status(&wish_id, WishStatus::Done, false, cx);
    }

    pub(super) fn apply_worker_restriction(
        &mut self,
        text: &str,
        intent: Option<&MessageIntent>,
        area_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if !WorkerScope::revokes(text) {
            return;
        }
        let ws = &self.staff.ws;
        let target = match intent {
            Some(i) => i
                .wish_id()
                .and_then(|wid| ws.maps.values().find(|m| m.wish_id == wid)),
            None => ws.focused_map(),
        };
        let Some(map) = target.filter(|m| {
            m.execution_approved
                && area_id.is_none_or(|id| m.area_id.as_deref().is_none_or(|a| a == id))
        }) else {
            return;
        };
        let old = WorkerScope::for_map(map);
        if !old.has_explicit_action() && !WorkerScope::confirmed(&map.id, text).read_only {
            return;
        }
        let id = map.id.clone();
        // 撤回授权即使在排队模式下也要终止旧的 ACP 会话。失败时不能让旧策略继续生效。
        let managed = map.host_schedule.is_some();
        let resume = !managed
            && !self.worker_paused_by_user(&id)
            && self
                .staff
                .ws
                .map_worker_runs
                .get(&id)
                .is_some_and(|r| r.status.is_active());
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let roots = map
            .worker_config
            .as_ref()
            .and_then(|c| c.grant.as_ref())
            .map(|g| g.project_roots.clone())
            .unwrap_or_else(|| self.map_project_roots(&ws_id, map));
        let mut updated = map.clone();
        let goal = if old.read_only {
            format!("只读。{text}")
        } else {
            text.to_owned()
        };
        updated
            .worker_config
            .get_or_insert_with(Default::default)
            .grant = Some(norma::protocol::MapWorkerGrant {
            confirmed_goal: goal,
            restricted: Some(true),
            repository: None,
            project_roots: roots,
            confirmed_at_ms: brain::session_store::now_ms(),
        });
        self.stop_and_release_map_worker(&id, cx);
        self.staff.ws.maps.insert(id.clone(), updated.clone());
        if let Some(store) = self.workspace_session_store() {
            let persist_ws = ws_id.clone();
            let work = cx
                .background_executor()
                .spawn(async move { store.install_worker_config(&persist_ws, &updated) });
            cx.spawn(async move |app, cx| {
                let saved = work.await;
                let _ = app.update(cx, |app, cx| {
                    if app.desktop_workspace.active_id.as_ref() != Some(&ws_id) {
                        return;
                    }
                    match saved {
                        Ok(m)
                            if managed
                                && app
                                    .staff
                                    .ws
                                    .maps
                                    .get(&m.id)
                                    .is_none_or(|old| old.revision <= m.revision) =>
                        {
                            app.staff.ws.maps.insert(m.id.clone(), m);
                        }
                        Err(e) => app.staff.error = Some(crate::app::staff::error_message(e.code)),
                        _ => {}
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        if resume {
            if let Err(e) = self.start_or_resume_map_worker(
                id,
                super::map_worker_host::MapWorkerStartArgs {
                    prompt: Some(text.to_owned()),
                    ..Default::default()
                },
                cx,
            ) {
                self.staff.error = Some(crate::app::staff::error_message(e));
            }
        }
    }

    pub(crate) fn pause_map_worker(
        &mut self,
        map_id: &str,
        expected_run: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(ws_id) = self.desktop_workspace.active_id.as_deref() else {
            return;
        };
        if super::map_worker_runtime::cancel_current_turn(ws_id, map_id, expected_run).is_some() {
            tracing::info!(%ws_id, %map_id, "map worker paused manually");
            self.staff.ws.user_paused_workers.insert(map_id.to_owned());
            self.clear_worker_requests(map_id);
            if let Some(run) = self.staff.ws.map_worker_runs.get_mut(map_id) {
                run.status = MapWorkerStatus::PausedHitl;
                run.pause_reason = Some(PAUSE_REASON_USER.to_owned());
            }
            cx.notify();
        }
    }

    pub(super) fn worker_paused_by_user(&self, id: &str) -> bool {
        self.staff.ws.user_paused_workers.contains(id)
            || self
                .staff
                .ws
                .map_worker_runs
                .get(id)
                .is_some_and(|r| r.pause_reason.as_deref() == Some(PAUSE_REASON_USER))
    }
    pub(super) fn require_worker_wake_allowed(&self, id: &str) -> Result<(), String> {
        if self.worker_paused_by_user(id)
            || self
                .staff
                .ws
                .maps
                .get(id)
                .and_then(|m| m.host_schedule.as_ref())
                .is_some_and(|s| {
                    s.control != norma::protocol::HostControl::Enabled
                        || s.attempt.as_ref().is_some_and(|a| {
                            matches!(
                                a.stage,
                                norma::protocol::HostStage::Interrupted
                                    | norma::protocol::HostStage::Review
                            )
                        })
                })
        {
            return Err(PAUSE_REASON_USER.into());
        }
        if self.staff.ws.map_worker_runs.get(id).is_some_and(|r| {
            r.status == MapWorkerStatus::Completed
                || (r.pause_reason.as_deref() == Some(PAUSE_REASON_REVIEW)
                    && self
                        .staff
                        .ws
                        .maps
                        .get(id)
                        .is_some_and(brain::lane::map_worker_continuation::ready_for_review))
        }) {
            return Err(PAUSE_REASON_REVIEW.into());
        }
        Ok(())
    }

    pub(super) fn clear_worker_requests(&mut self, id: &str) {
        if let Some(requests) = self.staff.ws.visible_worker_requests_mut() {
            requests.permissions.retain(|p| p.map_id != id);
            requests.questions.retain(|q| q.map_id != id);
        }
    }

    pub(super) fn worker_event_current(&self, ws: &str, id: &str, run: &str) -> bool {
        if super::map_worker_runtime::active_run_id(ws, id).is_some_and(|r| r != run) {
            return false;
        }
        if self.desktop_workspace.active_id.as_deref() != Some(ws) {
            return true;
        }
        !self.staff.ws.user_paused_workers.contains(id)
            && self
                .staff
                .ws
                .worker_event_runs
                .get(id)
                .is_none_or(|current| current == run)
            && self.staff.ws.maps.get(id).is_none_or(|m| {
                !m.nodes.iter().any(|n| {
                    n.id == m.destination_id && n.status == norma::protocol::NodeStatus::Done
                })
            })
    }
}
