//! 工作空间级常驻幕僚单会话加载、翻页、跨页锚点定位、只读历史归档、统一鉴权与用户主权写操作。

use super::*;
use brain::knowledge_map::WorkspaceAreaCatalog;
use brain::session_store::legacy_archive::{read_workspace_legacy_archive, LegacyProjectRef};
use brain::session_store::{segments, WorkspaceSessionStore};
use brain::staff::gate::{
    authorize_map_worker, authorize_workspace_staff, BrainRole, MapWorkerBinding,
    WorkspaceGateContext,
};

pub(crate) enum WorkspaceBrainCaller {
    Main,
    Staff,
    MapWorker(MapWorkerBinding),
}
use brain::staff::policy::Verdict;
use norma::protocol::{BrainOp, ProjectQueryKind, WorkspaceProjectSummary};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

const INITIAL_MESSAGE_PAGE: usize = 60;

impl MultisoulApp {
    pub(crate) fn is_valid_brain_token(token: &str, cx: &gpui::App) -> bool {
        owner::try_shared(cx)
            .and_then(|shared| shared.tokens())
            .and_then(|t| t.role(token))
            .is_some()
    }

    pub(crate) fn workspace_session_store(&self) -> Option<Arc<WorkspaceSessionStore>> {
        config::state_dir().map(|dir| Arc::new(WorkspaceSessionStore::new(dir)))
    }

    pub(crate) fn workspace_area_catalog(&self) -> WorkspaceAreaCatalog {
        let Some(ws_id) = self.desktop_workspace.active_id.as_deref() else {
            return WorkspaceAreaCatalog::default();
        };
        self.workspace_area_catalog_for(ws_id)
    }

    pub(super) fn workspace_area_catalog_for(&self, ws_id: &str) -> WorkspaceAreaCatalog {
        WorkspaceAreaCatalog::from_pairs(
            self.desktop_workspace
                .areas
                .iter()
                .filter(|area| area.desktop_workspace_id == ws_id)
                .map(|area| (area.id.clone(), area.display_name.clone())),
        )
    }

    pub(crate) fn workspace_projects_summary(
        &self,
        cx: &gpui::App,
    ) -> Vec<WorkspaceProjectSummary> {
        let Some(ws_id) = self.desktop_workspace.active_id.as_deref() else {
            return Vec::new();
        };
        self.workspace_projects_for(ws_id, cx)
    }

    fn workspace_projects_for(&self, ws_id: &str, cx: &gpui::App) -> Vec<WorkspaceProjectSummary> {
        self.desktop_workspace
            .areas
            .iter()
            .filter(|area| area.desktop_workspace_id == ws_id)
            .map(|area| {
                let key = (ws_id.to_owned(), area.id.clone());
                let session = self.desktop_workspace.sessions.get(&key);
                let (loaded, active_workers, pending_questions) = match session {
                    Some(entity) => {
                        let app = entity.read(cx);
                        let active = app
                            .runtime
                            .document
                            .nodes()
                            .iter()
                            .filter(|n| {
                                matches!(
                                    app.runtime.agent_task_state(n.id),
                                    Some(
                                        AgentTaskState::Thinking
                                            | AgentTaskState::RunningTool { .. }
                                            | AgentTaskState::WaitingApproval { .. }
                                            | AgentTaskState::WaitingQuestion
                                    )
                                )
                            })
                            .count();
                        let questions = app.runtime.questions().len();
                        (true, active, questions)
                    }
                    None => (false, 0, 0),
                };
                WorkspaceProjectSummary {
                    area_id: area.id.clone(),
                    name: area.display_name.clone(),
                    root: area.root.to_string_lossy().into_owned(),
                    loaded,
                    active_workers,
                    pending_questions,
                }
            })
            .collect()
    }

    /// 异步加载当前桌面工作空间的常驻单会话元数据、分页消息、愿望、知识地图与永久决策账本。
    pub(crate) fn ensure_workspace_staff_loaded(&mut self, cx: &mut Context<Self>) {
        if self.desktop_host.is_some() {
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        if self.staff.ws.loaded_workspace_id.as_deref() != Some(ws_id.as_str()) {
            self.staff.ws.reset_for_workspace(Some(ws_id.clone()));
            self.staff.model_picker.close_immediate();
            self.sync_staff_images_slot();
            self.staff.error = None;
            self.staff.toast = None;
            crate::norma::endpoint::register_desktop_host(&ws_id, cx.weak_entity(), cx);
        }
        self.ensure_active_staff_model_catalog(cx);
        if self.staff.ws.loading || self.staff.ws.session_meta.is_some() {
            return;
        }
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let load_epoch = self.staff.ws.slash.conversation_epoch;
        self.staff.ws.loading = true;
        let load_ws = ws_id.clone();
        let image_dir = self
            .database_paths
            .app_db_path()
            .with_extension("mobile-images")
            .join(format!("desktop-ws_{}", ws_id.replace(':', "_")));
        let active_maps = super::map_worker_runtime::active_map_ids(&load_ws);
        let work = cx.background_executor().spawn(async move {
            let meta = store.load_or_init_session(&load_ws)?;
            let dir = store.workspace_dir(&load_ws);
            let messages = segments::read_page(&dir, None, INITIAL_MESSAGE_PAGE)?;
            let has_more = messages.first().is_some_and(|first| first.seq > 1);
            store.recover_delivery_status(&load_ws)?;
            let wishes_snap = store.list_wishes_versioned(&load_ws)?;
            let (raw_maps, raw_runs) =
                store.reconcile_orphaned_running_maps(&load_ws, &active_maps)?;
            let mut traces = BTreeMap::new();
            for m in &raw_maps {
                if let Ok(items) = store.read_worker_traces(&load_ws, &m.id, 120) {
                    if !items.is_empty() {
                        traces.insert(m.id.clone(), items);
                    }
                }
            }
            let maps: BTreeMap<_, _> = raw_maps.into_iter().map(|m| (m.id.clone(), m)).collect();
            let runs: BTreeMap<_, _> = raw_runs
                .into_iter()
                .map(|r| (r.map_id.clone(), r))
                .collect();
            let decisions = store.read_decisions(&load_ws)?;
            let mut drafts = store.load_drafts(&load_ws, &meta.session_id).ok();
            if let Some(book) = &mut drafts {
                for paths in book.images.values_mut() {
                    paths.retain(|path| {
                        std::path::Path::new(path).parent() == Some(image_dir.as_path())
                    });
                }
            }
            let prefs = store.load_preferences(&load_ws);
            Ok::<_, std::io::Error>((
                meta,
                messages,
                has_more,
                wishes_snap,
                maps,
                runs,
                traces,
                decisions,
                prefs,
                drafts,
            ))
        });
        cx.spawn(async move |app, cx| {
            let result = work.await;
            let _ = app.update(cx, |app, cx| {
                if app.staff.ws.loaded_workspace_id.as_deref() != Some(ws_id.as_str()) {
                    return;
                }
                app.staff.ws.loading = false;
                match result {
                    Ok((
                        meta,
                        messages,
                        has_more,
                        wishes_snap,
                        maps,
                        runs,
                        traces,
                        decisions,
                        prefs,
                        drafts,
                    )) => {
                        if app.staff.ws.slash.conversation_epoch == load_epoch {
                            app.staff.ws.session_meta = Some(meta);
                            if let Some(drafts) = drafts {
                                app.restore_staff_drafts(drafts);
                            }
                            app.staff.ws.messages = messages;
                            app.staff.ws.has_more_messages = has_more;
                        }
                        app.staff
                            .ws
                            .apply_wishes_snapshot(wishes_snap.wishes, wishes_snap.version);
                        let mut maps = maps;
                        for (id, map) in std::mem::take(&mut app.staff.ws.maps) {
                            if maps.get(&id).is_some_and(|old| old.revision < map.revision) {
                                maps.insert(id, map);
                            }
                        }
                        app.staff.ws.maps = maps;
                        // 加载期间收到的实时回执优先于磁盘快照。
                        let mut runs = runs;
                        runs.append(&mut app.staff.ws.map_worker_runs);
                        app.staff.ws.map_worker_runs = runs;
                        app.staff.ws.refresh_worker_waiting_status();
                        app.staff.ws.map_worker_traces = traces;
                        app.staff.ws.decisions = decisions;
                        app.apply_loaded_workspace_model_preferences(prefs);
                        if app.staff.ws.focused_wish_id.is_none() {
                            let ws = &mut app.staff.ws;
                            if let Some(id) = &ws.drafts.saved.focus {
                                ws.focused_wish_id = ws
                                    .wishes
                                    .iter()
                                    .find(|w| {
                                        w.id == *id
                                            && w.status != norma::protocol::WishStatus::Archived
                                    })
                                    .map(|w| w.id.clone());
                            } else if let Some(last) = ws.messages.last() {
                                ws.focused_wish_id = last
                                    .intent
                                    .as_ref()
                                    .and_then(|i| i.wish_id())
                                    .filter(|id| ws.wishes.iter().any(|w| w.id == *id))
                                    .map(str::to_owned);
                            } else {
                                ws.focused_wish_id = ws.focused_wish().map(|w| w.id.clone());
                            }
                        }
                        app.staff.matters.graph = app.staff.ws.chat_wish().is_none()
                            && app.staff.ws.focused_map().is_some();
                        if app.staff.ws.focused_map_id.is_none() {
                            app.staff.ws.focused_map_id =
                                app.staff.ws.focused_map().map(|m| m.id.clone());
                        }
                        app.staff.ws.sync_list_count();
                    }
                    Err(error) => tracing::warn!(%error, "加载工作空间常驻幕僚单会话失败"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn ensure_workspace_legacy_archive_loaded(&mut self, cx: &mut Context<Self>) {
        if self.staff.ws.legacy_loaded {
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some(state_dir) = config::state_dir() else {
            return;
        };
        let refs: Vec<LegacyProjectRef> = self
            .desktop_workspace
            .areas
            .iter()
            .filter(|a| a.desktop_workspace_id == ws_id)
            .map(|a| LegacyProjectRef {
                area_id: a.id.clone(),
                project_name: a.display_name.clone(),
                project_workspace_id: format!("desktop:{ws_id}:{}", a.id),
            })
            .collect();
        self.staff.ws.legacy_loaded = true;
        let work = cx
            .background_executor()
            .spawn(async move { read_workspace_legacy_archive(&state_dir, &refs) });
        cx.spawn(async move |app, cx| {
            let archive = work.await;
            let _ = app.update(cx, |app, cx| {
                if app.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str()) {
                    app.staff.ws.legacy_archive = archive;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn authorize_workspace_brain_op(
        &mut self,
        token: &str,
        op: &mut BrainOp,
        cx: &mut gpui::App,
    ) -> Result<WorkspaceBrainCaller, String> {
        let Some(tokens) = owner::shared(cx).tokens() else {
            return Err("staff.invalid_source".to_owned());
        };
        let Some(role) = tokens.role(token) else {
            return Err("staff.invalid_source".to_owned());
        };
        if role == BrainRole::Main {
            return Ok(WorkspaceBrainCaller::Main);
        }
        if role == BrainRole::MapWorker {
            let binding = tokens
                .map_worker_binding(token)
                .ok_or_else(|| "staff.invalid_source".to_owned())?;
            let active_run = super::map_worker_runtime::active_run_id(
                &binding.desktop_workspace_id,
                &binding.map_id,
            );
            if let Verdict::Denied { code } =
                authorize_map_worker(op, &binding, active_run.as_deref())
            {
                return Err(code.to_owned());
            }
            return Ok(WorkspaceBrainCaller::MapWorker(binding));
        }
        let binding = tokens
            .staff_binding(token)
            .ok_or_else(|| "staff.invalid_source".to_owned())?;
        let active_ws = self.desktop_workspace.active_id.as_deref();
        let active_sess = self
            .staff
            .ws
            .generating
            .then(|| {
                self.staff
                    .ws
                    .session_meta
                    .as_ref()
                    .map(|m| m.session_id.as_str())
            })
            .flatten();
        let parent = self.staff.ws.active_turn_wish_id.as_deref();
        let area = self
            .staff
            .ws
            .wishes
            .iter()
            .find(|w| Some(w.id.as_str()) == parent)
            .and_then(|w| w.area_id.as_deref());
        if parent.is_some() {
            super::discussion::scope_draft(op, area);
            if self.staff.ws.slash.active_staff_token.as_deref() != Some(token)
                || matches!(op, BrainOp::Task { .. })
            {
                return Err("staff.invalid_source".into());
            }
        }
        if parent.is_some()
            && matches!(
                op,
                BrainOp::History { .. }
                    | BrainOp::Agents
                    | BrainOp::Questions
                    | BrainOp::Approvals
                    | BrainOp::Propose { .. }
            )
        {
            return Err("staff.invalid_source".into());
        }
        let area_ids: Vec<String> = self
            .desktop_workspace
            .areas
            .iter()
            .filter(|a| {
                a.desktop_workspace_id == binding.desktop_workspace_id
                    && (parent.is_none() || area == Some(a.id.as_str()))
            })
            .flat_map(|a| [a.id.clone(), a.display_name.clone()])
            .collect();
        let verdict = authorize_workspace_staff(
            role,
            op,
            &WorkspaceGateContext {
                caller_workspace_id: &binding.desktop_workspace_id,
                caller_session_id: &binding.session_id,
                active_workspace_id: active_ws,
                active_session_id: active_sess,
                workspace_area_ids: &area_ids,
            },
        );
        if let Verdict::Denied { code } = verdict {
            return Err(code.to_owned());
        }
        Ok(WorkspaceBrainCaller::Staff)
    }

    pub(crate) fn execute_workspace_staff_op_for_caller(
        &mut self,
        caller: WorkspaceBrainCaller,
        op: BrainOp,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        let scoped = matches!(caller, WorkspaceBrainCaller::Staff)
            && self.staff.ws.active_turn_wish_id.is_some();
        let (ws_id, worker_run) = match caller {
            WorkspaceBrainCaller::MapWorker(binding) => {
                (binding.desktop_workspace_id, Some(binding.run_id))
            }
            WorkspaceBrainCaller::Main | WorkspaceBrainCaller::Staff => (
                self.desktop_workspace
                    .active_id
                    .clone()
                    .ok_or_else(|| "island.staff_no_workspace".to_owned())?,
                None,
            ),
        };
        match op {
            BrainOp::Projects => {
                let mut projects = self.workspace_projects_for(&ws_id, cx);
                if scoped {
                    let area = self
                        .staff
                        .ws
                        .wishes
                        .iter()
                        .find(|w| Some(&w.id) == self.staff.ws.active_turn_wish_id.as_ref())
                        .and_then(|w| w.area_id.as_ref());
                    projects.retain(|p| Some(&p.area_id) == area);
                }
                let out =
                    json!({ "desktop_workspace_id": ws_id, "projects": projects }).to_string();
                Ok(gpui::Task::ready(Ok(out)))
            }
            BrainOp::ProjectQuery { kind, area_id } => {
                let resolved = self
                    .workspace_area_catalog()
                    .resolve(&area_id)
                    .map(|(id, _)| id)
                    .unwrap_or(area_id);
                let out = self.project_query_json(&ws_id, kind, &resolved, cx);
                Ok(gpui::Task::ready(Ok(out.to_string())))
            }
            BrainOp::Agents => {
                let out = self.project_query_json(&ws_id, ProjectQueryKind::Agents, "", cx);
                Ok(gpui::Task::ready(Ok(out.to_string())))
            }
            BrainOp::Approvals => {
                let out = self.project_query_json(&ws_id, ProjectQueryKind::Approvals, "", cx);
                Ok(gpui::Task::ready(Ok(out.to_string())))
            }
            BrainOp::Questions => {
                let out = self.project_query_json(&ws_id, ProjectQueryKind::Questions, "", cx);
                Ok(gpui::Task::ready(Ok(out.to_string())))
            }
            BrainOp::Wish { op } => self.execute_workspace_wish_op(ws_id, op, cx),
            BrainOp::Map { op } => self.execute_workspace_map_op(ws_id, op, worker_run, cx),
            BrainOp::Task { op } => self.execute_workspace_task_op(ws_id, op, window, cx),
            BrainOp::Propose {
                agent,
                title,
                task,
                why,
            } => self.execute_workspace_legacy_propose(ws_id, agent, title, task, why, cx),
            BrainOp::History {
                agent,
                worker,
                area_id,
                last,
                grep,
            } => self.execute_workspace_history(
                super::workspace_task_ops::WorkspaceHistoryQuery {
                    ws_id,
                    agent: (!agent.trim().is_empty()).then_some(agent),
                    worker,
                    area_id,
                    last,
                    grep,
                },
                cx,
            ),
            BrainOp::Report { text, .. } => self.execute_workspace_report(text, cx),
            _ => Err("staff.invalid_source".to_owned()),
        }
    }
}
