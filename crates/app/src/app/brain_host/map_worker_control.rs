//! 用户撤权和暂停必须抢在幕僚排队、跨线程回调和下一次工具调用之前生效。
use super::*;
use brain::acp::worker_scope::WorkerScope;
use brain::lane::map_worker_continuation::{PAUSE_REASON_REVIEW, PAUSE_REASON_USER};
use norma::protocol::{MapWorkerStatus, MessageIntent};

impl MultisoulApp {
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
            Some(i) => ws.maps.values().find(|m| m.wish_id == i.wish_id()),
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
        let resume = !self.worker_paused_by_user(&id)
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
            repository: None,
            project_roots: roots,
            confirmed_at_ms: brain::session_store::now_ms(),
        });
        self.stop_and_release_map_worker(&id, cx);
        self.staff.ws.maps.insert(id.clone(), updated.clone());
        if let Some(store) = self.workspace_session_store() {
            cx.background_executor()
                .spawn(async move {
                    if let Err(e) = store.install_worker_config(&ws_id, &updated) {
                        tracing::warn!(code=%e.code,"worker restriction could not be saved");
                    }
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
        if self.worker_paused_by_user(id) {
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
        self.staff
            .ws
            .pending_worker_permissions
            .retain(|p| p.map_id != id);
        self.staff
            .ws
            .pending_worker_questions
            .retain(|p| p.map_id != id);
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
