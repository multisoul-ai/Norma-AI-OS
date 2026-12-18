//! Authenticated task commands run disk IO off the GPUI thread.
use super::*;
use norma::protocol::StaffOp;
use std::sync::Arc;

mod assign;
mod decisions;
mod dispatch;
mod events;
mod input;
mod pick;
mod resume;
mod worker_questions;

impl MultisoulApp {
    pub(crate) fn staff_store(&self) -> Result<Arc<brain::staff::TaskStore>, String> {
        self.staff_ready().map_err(str::to_owned)?;
        self.brain
            .client
            .as_ref()
            .and_then(|client| client.tasks())
            .ok_or_else(|| "island.staff_loading".to_owned())
    }

    pub(crate) fn start_staff_command(
        &mut self,
        token: &str,
        mut op: StaffOp,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        if !self.brain.token_matches(token) {
            return Err("staff.invalid_source".to_owned());
        }
        if let StaffOp::Adopt {
            task_id,
            proposal_id,
        } = op
        {
            return self.dispatch_staff_worker(task_id, proposal_id, token.to_owned(), cx);
        }
        match &mut op {
            StaffOp::Assign {
                agent,
                owner_of: Some(_),
                ..
            } => {
                *agent = self
                    .roster_entry_if_named_target(agent)
                    .ok_or_else(|| "staff.owner_unresolved".to_owned())?
                    .name;
            }
            StaffOp::Propose { agent, .. } | StaffOp::Assign { agent, .. } => {
                self.resolve_staff_entry(agent)?;
            }
            _ => {}
        }
        if matches!(op, StaffOp::Assign { .. }) {
            return self.assign_staff_worker(op, token.to_owned(), cx);
        }
        self.write_staff_operation(op, false, cx)
    }

    /// 幕僚用 engine（如 claude）或旧的具名智能体名指向执行者。
    /// 可派类型只看编排里注册成功的引擎；同类型优先挑不忙的名册项。
    /// 没有名册时仍可派，宿主会按引擎另开一张卡片。找不到时列出可派引擎。
    pub(super) fn resolve_staff_entry(&self, id: &str) -> Result<agent::AgentRosterEntry, String> {
        let registered = self.registered_staff_engines();
        if let Some(provider) = registered
            .iter()
            .copied()
            .find(|provider| provider.slug().eq_ignore_ascii_case(id))
        {
            return Ok(self.staff_engine_binding(provider));
        }
        if let Some(entry) = self.roster_entry_by_name(id) {
            return Ok(entry);
        }
        let engines = registered
            .iter()
            .map(|provider| provider.slug())
            .collect::<Vec<_>>()
            .join(", ");
        Err(format!("staff.agent_unavailable\n{engines}"))
    }

    /// 引擎 id 和没有名册的回退卡片都不算点名目标。
    pub(super) fn roster_entry_if_named_target(&self, id: &str) -> Option<agent::AgentRosterEntry> {
        if self
            .registered_staff_engines()
            .iter()
            .any(|provider| provider.slug().eq_ignore_ascii_case(id))
        {
            return None;
        }
        self.roster_entry_by_name(id)
            .filter(|entry| entry.definition_id != 0)
    }

    fn roster_entry_by_name(&self, id: &str) -> Option<agent::AgentRosterEntry> {
        let registered = self.registered_staff_engines();
        let mut matches = self
            .agent_roster_for_provider()
            .into_iter()
            .filter(|entry| {
                entry.enabled
                    && registered
                        .iter()
                        .any(|provider| provider.profile() == entry.profile)
                    && (entry.name.eq_ignore_ascii_case(id)
                        || entry.speech_alias.as_deref().is_some_and(|alias| {
                            alias.chars().count() >= 2 && alias.eq_ignore_ascii_case(id)
                        }))
            });
        let entry = matches.next()?;
        matches.next().is_none().then_some(entry)
    }

    fn staff_engine_binding(
        &self,
        provider: norma::orchestration::OrchestrationProvider,
    ) -> agent::AgentRosterEntry {
        let profile = provider.profile();
        let found: Vec<_> = self
            .agent_roster_for_provider()
            .into_iter()
            .filter(|entry| entry.enabled && entry.profile == profile)
            .collect();
        // 幕僚派出的卡不挂 definition_id，busy 看不到它们；按同名卡数量分散，避免全派给同一个名字。
        let load = |entry: &agent::AgentRosterEntry| {
            self.runtime
                .document
                .nodes()
                .iter()
                .filter(|node| {
                    matches!(&node.kind, canvas::CanvasNodeKind::Agent(spec)
                        if spec.alias.as_deref() == Some(entry.name.as_str()))
                })
                .count()
        };
        let mut candidates: Vec<_> = found.iter().collect();
        pick::least_loaded(&mut candidates, load)
            .cloned()
            .unwrap_or_else(|| agent::AgentRosterEntry {
                definition_id: 0,
                name: provider.display_name().to_owned(),
                speech_alias: None,
                profile,
                enabled: true,
                active_node_id: None,
                tracking: agent::AgentTrackingMode::Untracked,
                busy: false,
                task_state: agent::AgentTaskState::Ready,
            })
    }

    pub(crate) fn write_staff_operation(
        &mut self,
        op: StaffOp,
        manual: bool,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        self.write_scoped_staff_operation(op, manual, None, cx)
    }

    pub(in crate::app) fn write_scoped_staff_operation(
        &mut self,
        op: StaffOp,
        manual: bool,
        read_desktop_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        let store = self.staff_store()?;
        let scope = self
            .brain_scope()
            .ok_or_else(|| "island.staff_no_workspace".to_owned())?;
        let wake = matches!(op, StaffOp::Message { .. })
            .then(|| op.task_id().unwrap_or_default().to_owned());
        let workspace = scope.workspace_id.clone();
        let wakes = store.clone();
        let work = cx.background_executor().spawn(async move {
            if let StaffOp::Create { title } = op {
                return store
                    .create_task(&workspace, &title, read_desktop_id)
                    .map(|task| vec![task]);
            }
            if manual {
                if let StaffOp::Phase { task_id, phase } = op {
                    return store
                        .update(&workspace, &task_id, |task| {
                            task.set_phase(phase, true);
                            Ok(())
                        })
                        .map(|task| vec![task]);
                }
            }
            store.execute(&workspace, op)
        });
        Ok(cx.spawn(async move |app, cx| {
            let tasks = work.await.map_err(|error| error.to_string())?;
            let output = serde_json::to_string(&tasks).map_err(|error| error.to_string())?;
            app.update(cx, |app, cx| {
                if app.brain_scope().as_ref() != Some(&scope) {
                    return;
                }
                app.receive_staff_tasks(tasks, cx);
                if let Some(task_id) = wake {
                    app.push_brain(BrainEventKind::TaskRequest { task_id });
                }
                if let Some(scope) = app.brain_scope() {
                    for (workspace, task_id) in wakes.take_restart_wakes() {
                        if workspace == scope.workspace_id {
                            app.push_brain(BrainEventKind::WorkerRestarted { task_id });
                        }
                    }
                }
            })
            .map_err(|_| "staff.invalid_source".to_owned())?;
            Ok(output)
        }))
    }

    pub(crate) fn load_staff_tasks(&mut self, cx: &mut Context<Self>) {
        if self.staff.loaded || self.staff.loading || self.staff.error.is_some() {
            return;
        }
        match self.write_staff_operation(StaffOp::List, false, cx) {
            Ok(work) => {
                self.staff.loading = true;
                cx.spawn(async move |app, cx| {
                    let result = work.await;
                    let _ = app.update(cx, |app, cx| {
                        app.staff.loading = false;
                        app.staff.error = result.err().map(crate::app::staff::error_message);
                        app.notify_staff(cx);
                    });
                })
                .detach();
            }
            // The shared service starts asynchronously. This is not a failed list request.
            Err(error) if error == "island.staff_loading" => {}
            Err(error) => self.staff.error = Some(crate::app::staff::error_message(error)),
        }
    }
}
