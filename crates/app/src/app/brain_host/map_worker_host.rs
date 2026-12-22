//! 推进图唯一 ACP Worker 的 GPUI 宿主控制层：
//! 负责按图启动/续跑、信箱发信/显式打断、处理审批与提问回传、以及回合结束后自动唤醒 Super（D11）。

use super::map_worker_runtime::{self, MapWorkerLaunchSpec, MapWorkerUiEvent};
use super::*;
use brain::acp::worker_hosts::{WorkerPermissionReply, WorkerQuestionReply};
use brain::backend::{Backend, BackendKind, PHASE1_MAP_WORKER_BACKENDS};
use brain::session_store::now_ms;
use norma::protocol::{MapWorkerAction, MapWorkerConfig, MapWorkerStatus, QuestionAnswer};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct MapWorkerStartArgs {
    pub backend: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub focus_node_id: Option<String>,
    pub prompt: Option<String>,
}

impl MultisoulApp {
    /// 卡片、状态栏与派发共享同一份后台快照，避免每次重绘都启动 CLI 探测。
    pub(crate) fn installed_map_worker_backends(&self) -> impl Iterator<Item = &Backend> {
        self.brain
            .installed_backends()
            .iter()
            .filter(|b| b.kind.is_map_worker_supported())
    }

    pub(crate) fn map_worker_backend_availability(
        &self,
    ) -> [(BackendKind, bool); PHASE1_MAP_WORKER_BACKENDS.len()] {
        PHASE1_MAP_WORKER_BACKENDS.map(|kind| {
            (
                kind,
                self.installed_map_worker_backends().any(|b| b.kind == kind),
            )
        })
    }

    /// 解析当前推进图生效的 ACP Worker 配置（优先级：显式覆盖 > 地图已保存配置 > 全局幕僚偏好 > 首个已安装一期后端）。
    pub(crate) fn resolve_map_worker_config(
        &self,
        map_id: &str,
        backend_override: Option<&str>,
        model_override: Option<String>,
        effort_override: Option<String>,
        cx: &gpui::App,
    ) -> Result<(Backend, Option<String>, Option<String>), String> {
        if self.brain.installed.is_none() {
            return Err("island.staff_loading".to_owned());
        }
        let first = self
            .installed_map_worker_backends()
            .next()
            .ok_or_else(|| "staff.map_worker.no_acp_backend".to_owned())?;
        let saved_cfg = self
            .staff
            .ws
            .maps
            .get(map_id)
            .and_then(|m| m.worker_config.clone());
        let saved_default_agent = self
            .staff
            .ws
            .maps
            .get(map_id)
            .and_then(|m| m.default_agent.clone());
        let wanted_kind = backend_override
            .and_then(BackendKind::from_slug)
            .or_else(|| {
                saved_cfg
                    .as_ref()
                    .and_then(|c| BackendKind::from_slug(&c.backend))
            })
            .or_else(|| {
                saved_default_agent
                    .as_deref()
                    .and_then(BackendKind::from_slug)
            })
            .or_else(|| {
                self.brain_active_backend(cx)
                    .filter(|k| k.is_map_worker_supported())
            });
        let backend = match wanted_kind {
            Some(kind) if !kind.is_map_worker_supported() => {
                return Err("staff.map_worker.backend_unsupported".to_owned());
            }
            Some(kind) => self
                .installed_map_worker_backends()
                .find(|b| b.kind == kind)
                .ok_or_else(|| "staff.map_worker.backend_not_installed".to_owned())?,
            None => first,
        };
        let model = model_override.or_else(|| {
            saved_cfg
                .as_ref()
                .filter(|c| BackendKind::from_slug(&c.backend) == Some(backend.kind))
                .and_then(|c| c.model.clone())
        });
        let effort = effort_override.or_else(|| {
            saved_cfg
                .as_ref()
                .filter(|c| BackendKind::from_slug(&c.backend) == Some(backend.kind))
                .and_then(|c| c.effort.clone())
        });
        Ok((backend.clone(), model, effort))
    }

    /// 汇总本张推进图（及未排除节点）关联的全部项目绝对路径，供多项目白名单放行。
    pub(crate) fn map_project_roots(
        &self,
        ws_id: &str,
        map: &norma::protocol::KnowledgeMap,
    ) -> Vec<PathBuf> {
        // 有明确项目时不从模型新增的跨项目节点扩权。多项目范围在确认卡上完整展示。
        let area_id = self
            .staff
            .ws
            .wishes
            .iter()
            .find(|w| w.id == map.wish_id)
            .and_then(|w| w.area_id.as_deref())
            .or(map.area_id.as_deref());
        let mut roots = Vec::new();
        for area in self
            .desktop_workspace
            .areas
            .iter()
            .filter(|a| a.desktop_workspace_id == ws_id)
        {
            if area_id.is_none_or(|id| id == area.id) && !roots.contains(&area.root) {
                roots.push(area.root.clone());
            }
        }
        roots
    }

    /// 启动或续跑单张推进图的唯一 ACP Worker；自动持久化 `worker_config` 并挂载事件泵。
    pub(crate) fn start_or_resume_map_worker(
        &mut self,
        map_id: String,
        args: MapWorkerStartArgs,
        cx: &mut Context<Self>,
    ) -> Result<(&'static str, String), String> {
        let MapWorkerStartArgs {
            backend: backend_override,
            model: model_override,
            effort: effort_override,
            focus_node_id,
            prompt: prompt_override,
        } = args;
        let ws_id = self
            .desktop_workspace
            .active_id
            .clone()
            .ok_or_else(|| "island.staff_no_workspace".to_owned())?;
        let store = self
            .workspace_session_store()
            .ok_or_else(|| "island.staff_loading".to_owned())?;
        let tokens = owner::shared(cx)
            .tokens()
            .ok_or_else(|| "island.staff_loading".to_owned())?;
        let state_dir = config::state_dir().ok_or_else(|| "island.staff_loading".to_owned())?;
        let paths =
            norma::orchestration::InstallPaths::for_current_process().map_err(|e| e.to_string())?;
        let (backend, model, effort) = self.resolve_map_worker_config(
            &map_id,
            backend_override.as_deref(),
            model_override,
            effort_override,
            cx,
        )?;
        let Some(map) = self.staff.ws.maps.get_mut(&map_id) else {
            return Err("map.not_found".to_owned());
        };
        if map.host_schedule.is_some() && backend.kind != BackendKind::ClaudeCode {
            return Err("staff.map_worker.unsupported_host".into());
        }
        if map.host_schedule.is_some()
            && (!map.execution_approved
                || map
                    .worker_config
                    .as_ref()
                    .and_then(|c| c.grant.as_ref())
                    .is_none())
        {
            return Err(brain::lane::map_worker_continuation::PAUSE_REASON_UNAPPROVED.into());
        }
        if !map.execution_approved
            && map
                .worker_config
                .as_ref()
                .is_some_and(|c| c.grant.is_some())
        {
            return Err(brain::lane::map_worker_continuation::PAUSE_REASON_UNAPPROVED.into());
        }
        map.execution_approved = true;
        map.default_agent = Some(backend.kind.slug().to_owned());
        map.worker_config = Some(MapWorkerConfig {
            grant: map.worker_config.as_ref().and_then(|c| c.grant.clone()),
            backend: backend.kind.slug().to_owned(),
            model: model.clone(),
            effort: effort.clone(),
        });
        map.updated_at_ms = now_ms();
        let saved_map = map.clone();
        let wish = self
            .staff
            .ws
            .wishes
            .iter()
            .find(|w| w.id == saved_map.wish_id)
            .cloned();
        let mut projects = self.workspace_projects_summary(cx);
        let mut project_roots = self.map_project_roots(&ws_id, &saved_map);
        if let Some(grant) = saved_map
            .worker_config
            .as_ref()
            .and_then(|c| c.grant.as_ref())
        {
            project_roots.retain(|p| grant.project_roots.contains(p));
        }
        projects.retain(|project| {
            project_roots
                .iter()
                .any(|p| p.as_path() == std::path::Path::new(&project.root))
        });
        let (ui_tx, ui_rx) = async_channel::unbounded::<MapWorkerUiEvent>();

        let (status, run_id) = map_worker_runtime::start_or_resume(MapWorkerLaunchSpec {
            ws_id: ws_id.clone(),
            map: saved_map,
            wish,
            projects,
            project_roots,
            backend,
            model,
            effort,
            focus_node_id,
            prompt_override,
            norma_bin: paths.bundled_cli,
            state_dir,
            store,
            tokens,
            ui_tx,
            autonomy: Arc::new(map_worker_runtime::WorkerAutonomy::default()),
        });
        self.staff.ws.user_paused_workers.remove(&map_id);
        self.staff
            .ws
            .worker_event_runs
            .insert(map_id.clone(), run_id.clone());
        if status == "started" {
            self.clear_worker_requests(&map_id);
            self.spawn_map_worker_event_pump(ws_id, map_id, run_id.clone(), ui_rx, cx);
        }
        cx.notify();
        Ok((status, run_id))
    }

    /// 向本推进图唯一 ACP Worker 发补充指令（默认排队，`interrupt=true` 显式打断保活续跑）；已停则自动冷启续跑。
    pub(crate) fn send_map_worker_instruction(
        &mut self,
        map_id: String,
        text: String,
        interrupt: bool,
        focus_node_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(&'static str, String), String> {
        let ws_id = self
            .desktop_workspace
            .active_id
            .clone()
            .ok_or_else(|| "island.staff_no_workspace".to_owned())?;
        if self
            .staff
            .ws
            .maps
            .get(&map_id)
            .is_some_and(|m| m.host_schedule.is_some())
        {
            self.require_worker_wake_allowed(&map_id)?;
        }
        if let Some((run_id, queued)) = map_worker_runtime::send_to_live(
            &ws_id,
            &map_id,
            text.clone(),
            interrupt,
            interrupt,
            focus_node_id.clone(),
        ) {
            self.staff.ws.user_paused_workers.remove(&map_id);
            if interrupt {
                self.clear_worker_requests(&map_id);
            }
            if let Some(run) = self.staff.ws.map_worker_runs.get_mut(&map_id) {
                run.pause_reason = None;
                run.queued_messages = queued;
            }
            cx.notify();
            return Ok((if interrupt { "interrupted" } else { "queued" }, run_id));
        }
        self.start_or_resume_map_worker(
            map_id,
            MapWorkerStartArgs {
                focus_node_id,
                prompt: Some(text),
                ..Default::default()
            },
            cx,
        )
    }

    pub(crate) fn pause_map_worker(&mut self, map_id: &str, cx: &mut Context<Self>) {
        let Some(ws_id) = self.desktop_workspace.active_id.as_deref() else {
            return;
        };
        if map_worker_runtime::cancel_current_turn(ws_id, map_id).is_some() {
            tracing::info!(%ws_id, %map_id, "map worker paused manually");
            self.staff.ws.user_paused_workers.insert(map_id.to_owned());
            self.clear_worker_requests(map_id);
            if let Some(run) = self.staff.ws.map_worker_runs.get_mut(map_id) {
                run.status = MapWorkerStatus::PausedHitl;
                run.pause_reason =
                    Some(brain::lane::map_worker_continuation::PAUSE_REASON_USER.to_owned());
            }
            cx.notify();
        }
    }

    pub(crate) fn stop_and_release_map_worker(&mut self, map_id: &str, cx: &mut Context<Self>) {
        let Some(ws_id) = self.desktop_workspace.active_id.as_deref() else {
            return;
        };
        map_worker_runtime::terminate_map_worker(ws_id, map_id);
        self.clear_worker_requests(map_id);
        self.staff
            .ws
            .worker_event_runs
            .insert(map_id.to_owned(), String::new());
        if let Some(run) = self.staff.ws.map_worker_runs.get_mut(map_id) {
            run.status = MapWorkerStatus::Idle;
            run.pause_reason = None;
            run.queued_messages = 0;
        }
        cx.notify();
    }

    pub(crate) fn resolve_map_worker_permission(
        &mut self,
        request_id: &str,
        allowed: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(requests) = self.staff.ws.visible_worker_requests_mut() else {
            return;
        };
        if let Some(pos) = requests
            .permissions
            .iter()
            .position(|entry| entry.request_id == request_id)
        {
            let pending = requests.permissions.remove(pos);
            let _ = pending.reply_tx.send(WorkerPermissionReply { allowed });
            self.staff.ws.refresh_worker_waiting_status();
            cx.notify();
        }
    }

    pub(crate) fn resolve_map_worker_question(
        &mut self,
        question_id: &str,
        answers: Option<Vec<QuestionAnswer>>,
        cx: &mut Context<Self>,
    ) {
        let Some(requests) = self.staff.ws.visible_worker_requests_mut() else {
            return;
        };
        if let Some(pos) = requests
            .questions
            .iter()
            .position(|entry| entry.question_id == question_id)
        {
            let pending = requests.questions.remove(pos);
            let _ = pending.reply_tx.send(WorkerQuestionReply { answers });
            self.staff.ws.refresh_worker_waiting_status();
            cx.notify();
        }
    }

    /// 供 Super（幕僚主 Agent）通过 `norma brain map worker ...` 操控本图唯一 ACP Worker。
    pub(super) fn execute_workspace_map_worker_action(
        &mut self,
        action: MapWorkerAction,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        if let MapWorkerAction::Start { map_id, .. } | MapWorkerAction::Send { map_id, .. } =
            &action
        {
            self.require_worker_wake_allowed(map_id)?;
        }
        if self
            .staff
            .ws
            .maps
            .get(action.map_id())
            .is_some_and(|map| map.host_schedule.is_some())
            && matches!(
                action,
                MapWorkerAction::Start { .. }
                    | MapWorkerAction::Send {
                        interrupt: true,
                        ..
                    }
            )
        {
            return Err(brain::knowledge_map::hosted::MANAGED.into());
        }
        let out = match action {
            MapWorkerAction::Start {
                map_id,
                backend,
                model,
                effort,
                focus_node_id,
                prompt,
            } => {
                let (status, run_id) = self.start_or_resume_map_worker(
                    map_id.clone(),
                    MapWorkerStartArgs {
                        backend,
                        model,
                        effort,
                        focus_node_id,
                        prompt,
                    },
                    cx,
                )?;
                let run = self.staff.ws.map_worker_runs.get(&map_id);
                json!({
                    "ok": true,
                    "status": status,
                    "map_id": map_id,
                    "run_id": run_id,
                    "backend": run.map(|r| r.backend.as_str()),
                    "model": run.and_then(|r| r.model.as_deref()),
                    "effort": run.and_then(|r| r.effort.as_deref()),
                })
            }
            MapWorkerAction::Send {
                map_id,
                text,
                interrupt,
                focus_node_id,
            } => {
                let (status, run_id) = self.send_map_worker_instruction(
                    map_id.clone(),
                    text,
                    interrupt,
                    focus_node_id,
                    cx,
                )?;
                json!({
                    "ok": true,
                    "status": status,
                    "map_id": map_id,
                    "run_id": run_id,
                })
            }
            MapWorkerAction::Cancel { map_id } => {
                self.pause_map_worker(&map_id, cx);
                json!({ "ok": true, "status": "paused", "map_id": map_id })
            }
            MapWorkerAction::Status { map_id } => {
                let run = self.staff.ws.map_worker_runs.get(&map_id);
                json!({ "ok": true, "map_id": map_id, "worker_run": run })
            }
        };
        Ok(gpui::Task::ready(Ok(out.to_string())))
    }

    pub(crate) fn stop_wish_map_worker(&mut self, wish_id: &str, cx: &mut Context<Self>) {
        if let Some(map_id) = self
            .staff
            .ws
            .wishes
            .iter()
            .find(|w| w.id == wish_id)
            .and_then(|w| w.map_id.clone())
        {
            self.stop_and_release_map_worker(&map_id, cx);
        }
    }
}
