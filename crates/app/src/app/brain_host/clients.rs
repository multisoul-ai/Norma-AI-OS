//! Project subscriptions to the single App-owned service.
use super::{owner, BrainHostState, MultisoulApp};
use gpui::Context;

impl BrainHostState {
    pub(super) fn is_running(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(owner::BrainClient::is_running)
    }

    pub(super) fn token(&self) -> Option<String> {
        self.client.as_ref().and_then(owner::BrainClient::token)
    }

    pub(super) fn tokens(&self) -> Option<brain::staff::gate::Tokens> {
        self.client.as_ref().and_then(owner::BrainClient::tokens)
    }
}

impl MultisoulApp {
    pub(in crate::app) fn stop_staff_turn(&self, task_id: &str, round: u64) {
        if let Some(client) = &self.brain.client {
            client.stop_staff_turn(task_id, round);
        }
    }

    pub(crate) fn ensure_brain_client(&mut self, cx: &mut Context<Self>) {
        // 桌面工作空间宿主即使 0 个项目也注册工作空间级作用域，确保 0 项目可启动幕僚且关单个项目不回收服务。
        if self.desktop_host.is_none() {
            if let Some(ws_id) = self.desktop_workspace.active_id.clone() {
                let scope = norma::protocol::BrainScope {
                    workspace_id: format!("desktop-ws:{ws_id}"),
                    route_id: format!("staff-ws:{ws_id}"),
                };
                if self
                    .brain
                    .client
                    .as_ref()
                    .is_some_and(|client| client.matches_scope(&scope))
                {
                    return;
                }
                let sandbox = self
                    .workspace_session_store()
                    .and_then(|s| s.sandbox_dir(&ws_id).ok())
                    .unwrap_or_else(std::env::temp_dir);
                self.release_brain_client();
                self.brain.client = Some(owner::shared(cx).register(scope, sandbox));
                return;
            }
        }
        let Some((scope, root)) = self.brain_scope().zip(self.runtime.workspace_root()) else {
            self.release_brain_client();
            return;
        };
        if self
            .brain
            .client
            .as_ref()
            .is_some_and(|client| client.matches_scope(&scope))
        {
            return;
        }
        let root = root.to_path_buf();
        self.release_brain_client();
        self.brain.client = Some(owner::shared(cx).register(scope, root));
    }

    /// 大脑服务被释放或重启：排队清零，仍在运行的回复在本地记为失败（存储里的由下一轮开始时修复）。
    fn interrupt_staff_turns(&mut self) {
        for activity in self.staff.activity.values_mut() {
            activity.interrupt();
        }
        for task in self.staff.tasks.values_mut() {
            task.recover_interrupted();
        }
    }

    pub(crate) fn release_brain_client(&mut self) {
        self.staff.worker_answers.clear();
        self.interrupt_staff_turns();
        self.brain.client = None;
        self.brain.active_generation = None;
        self.brain.tracked.clear();
        self.brain.last_turn.clear();
    }

    pub(super) fn sync_brain_client(&mut self, cx: &mut Context<Self>) {
        self.ensure_brain_client(cx);
        let owner = owner::shared(cx);
        if let Some(settings) = owner.settings() {
            self.brain.settings = Some(settings);
        }
        let generation = self
            .brain
            .client
            .as_ref()
            .and_then(owner::BrainClient::generation);
        if self.brain.active_generation != generation {
            if self.brain.active_generation.is_some() {
                self.interrupt_staff_turns();
            }
            self.brain.active_generation = generation;
            self.brain.tracked.clear();
            self.brain.last_turn.clear();
            if generation.is_some() {
                if ["island.staff_loading", "island.staff_disabled"]
                    .iter()
                    .any(|key| {
                        self.staff.error.as_ref() == Some(&ui::i18n::LocalizedText::new(key))
                    })
                {
                    self.staff.error = None;
                }
                if self.desktop_host.is_none() && self.workspace_id.is_none() {
                    self.ensure_workspace_staff_loaded(cx);
                } else {
                    self.load_staff_tasks(cx);
                }
            }
            self.notify_staff(cx);
        }
        if generation.is_some() {
            let pending: Vec<_> = self.brain.pending_events.borrow_mut().drain(..).collect();
            for event in pending {
                self.push_scoped_brain(event);
            }
        }
    }
}
