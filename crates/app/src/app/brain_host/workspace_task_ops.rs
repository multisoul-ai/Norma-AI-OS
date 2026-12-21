//! 工作空间级常驻幕僚 `task assign/propose`、`history`、`report` 命令执行与区域解析。

use super::*;
use brain::knowledge_map::{attach_proposal, validate_dispatchable};
use brain::session_store::now_ms;
use brain::staff::policy::{decide_dispatch, AssignDecision, DispatchContext};
use norma::protocol::{
    DecisionActor, DecisionKind, DecisionRecord, DecisionState, MapNodeRef, MessageIntent, StaffOp,
    StaffPart, StaffProposal, TaskMessage,
};
use serde_json::json;

pub(super) struct WorkspaceHistoryQuery {
    pub ws_id: String,
    pub agent: Option<String>,
    pub worker: Option<String>,
    pub area_id: Option<String>,
    pub last: Option<u32>,
    pub grep: Option<String>,
}

fn json_task(value: serde_json::Value) -> Result<gpui::Task<Result<String, String>>, String> {
    Ok(gpui::Task::ready(Ok(value.to_string())))
}

#[derive(Default)]
struct ProposalSpec {
    agent: String,
    title: String,
    prompt: String,
    why: String,
    model: Option<String>,
    area_id: Option<String>,
    map_ref: Option<MapNodeRef>,
    target_worker: Option<String>,
    downgrade: Option<String>,
    replaces: Option<u64>,
}

impl MultisoulApp {
    pub(super) fn execute_workspace_task_op(
        &mut self,
        ws_id: String,
        op: StaffOp,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        if let Some(task) = self.reject_archived_task_op(&op) {
            return Ok(task);
        }
        match op {
            StaffOp::Assign {
                agent,
                title,
                prompt,
                why,
                worker,
                model,
                area_id,
                map_ref,
                replaces,
                ..
            } => self.execute_workspace_assign(
                ws_id,
                ProposalSpec {
                    agent,
                    title,
                    prompt,
                    why,
                    model,
                    area_id,
                    map_ref,
                    target_worker: worker,
                    replaces,
                    ..Default::default()
                },
                window,
                cx,
            ),
            StaffOp::Propose {
                agent,
                title,
                prompt,
                why,
                model,
                area_id,
                map_ref,
                replaces,
                ..
            } => {
                let area_id = self.resolve_workspace_dispatch_area(
                    area_id.as_deref(),
                    map_ref.as_ref(),
                    None,
                );
                let pid = self.create_workspace_proposal(
                    &ws_id,
                    ProposalSpec {
                        agent,
                        title,
                        prompt,
                        why,
                        model,
                        area_id,
                        map_ref,
                        replaces,
                        ..Default::default()
                    },
                    cx,
                );
                json_task(json!({ "ok": true, "status": "proposed", "proposal_id": pid }))
            }
            _ => Err("staff.denied.session_permanent".to_owned()),
        }
    }

    pub(super) fn execute_workspace_legacy_propose(
        &mut self,
        ws_id: String,
        agent: String,
        title: String,
        task: String,
        why: String,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        let area_id = self.resolve_workspace_dispatch_area(None, None, None);
        let pid = self.create_workspace_proposal(
            &ws_id,
            ProposalSpec {
                agent,
                title,
                prompt: task,
                why,
                area_id,
                ..Default::default()
            },
            cx,
        );
        json_task(json!({ "ok": true, "status": "proposed", "proposal_id": pid }))
    }

    fn execute_workspace_assign(
        &mut self,
        ws_id: String,
        mut spec: ProposalSpec,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        let Some(area_id) = self.resolve_workspace_dispatch_area(
            spec.area_id.as_deref(),
            spec.map_ref.as_ref(),
            spec.target_worker.as_deref(),
        ) else {
            return json_task(json!({
                "ok": false,
                "code": "map.invalid_area",
                "details": "未能识别目标项目，请通过 --project 指定当前工作空间内的项目名或 area_id",
            }));
        };
        spec.area_id = Some(area_id.clone());

        let mut map_approved = false;
        let mut map_default_agent: Option<String> = None;
        if let Some(mref) = spec.map_ref.as_ref() {
            let Some(map) = self.staff.ws.maps.get(&mref.map_id).cloned() else {
                return json_task(
                    json!({ "ok": false, "code": "map.not_found", "details": mref.map_id }),
                );
            };
            if let Err(err) = validate_dispatchable(&map, &mref.node_id) {
                return json_task(err.to_receipt_json());
            }
            map_default_agent = map.default_agent.clone();
            if map.execution_approved {
                map_approved = true;
            } else if self.user_replied_after_map_creation(map.updated_at_ms) {
                if let Some(live_map) = self.staff.ws.maps.get_mut(&mref.map_id) {
                    live_map.execution_approved = true;
                    live_map.updated_at_ms = now_ms();
                    let saved = live_map.clone();
                    if let Some(store) = self.workspace_session_store() {
                        let bg_ws = ws_id.clone();
                        cx.background_executor()
                            .spawn(async move {
                                let _ = store.save_map(&bg_ws, &saved);
                            })
                            .detach();
                    }
                }
                map_approved = true;
            } else {
                spec.downgrade = Some("goal_not_approved".to_owned());
                let pid = self.create_workspace_proposal(&ws_id, spec, cx);
                return json_task(
                    json!({ "ok": true, "status": "proposed", "proposal_id": pid, "reason": "goal_not_approved" }),
                );
            }
        }

        if spec.agent.trim().is_empty() {
            spec.agent = map_default_agent.unwrap_or_else(|| "claude".to_owned());
        }
        let policy_overrides = self
            .staff
            .ws
            .session_meta
            .as_ref()
            .map(|m| m.policy_overrides.clone())
            .unwrap_or_default();
        let combined_text = format!("{}\n{}\n{}", spec.title, spec.prompt, spec.why);
        let decision = decide_dispatch(&DispatchContext {
            user_turn: false,
            named: false,
            auto_dispatch: map_approved || self.brain_autonomy().staff_auto_dispatch,
            text: &combined_text,
            area_id: Some(area_id.as_str()),
            agent: &spec.agent,
            policy_overrides: &policy_overrides,
        });
        if let AssignDecision::Propose(reason) = decision {
            let code = reason.code();
            spec.downgrade = Some(code.clone());
            let pid = self.create_workspace_proposal(&ws_id, spec, cx);
            return json_task(
                json!({ "ok": true, "status": "proposed", "proposal_id": pid, "reason": code }),
            );
        }

        if let Some(old_id) = spec.replaces {
            self.supersede_workspace_proposal(old_id);
        }
        // D2/D6 收口：工作空间幕僚不再创建画布 PTY 卡片；凡关联推进图统一路由到该图唯一 ACP Worker，无图则提示先建极简图。
        let Some(mref) = spec.map_ref.as_ref() else {
            return json_task(json!({
                "ok": false,
                "code": "map.required_for_worker",
                "hint": "请先用 wish create + map create 建出推进图（1 步小事建极简图），再调用 map worker start <map_id>",
            }));
        };
        let backend_arg = (!spec.agent.trim().is_empty()).then_some(spec.agent);
        self.require_worker_wake_allowed(&mref.map_id)?;
        let (status, run_id) = self.start_or_resume_map_worker(
            mref.map_id.clone(),
            super::map_worker_host::MapWorkerStartArgs {
                backend: backend_arg,
                model: spec.model,
                focus_node_id: Some(mref.node_id.clone()),
                prompt: Some(spec.prompt),
                ..Default::default()
            },
            cx,
        )?;
        let _ = window;
        json_task(json!({
            "ok": true,
            "status": status,
            "map_id": mref.map_id,
            "run_id": run_id,
            "dispatch_id": run_id,
        }))
    }

    fn user_replied_after_map_creation(&self, map_created_at_ms: i64) -> bool {
        self.staff.ws.messages.iter().rev().any(|record| {
            matches!(record.message, TaskMessage::User { .. })
                && record.at_ms > map_created_at_ms
                && !matches!(record.intent, Some(MessageIntent::ChartMap { .. }))
        })
    }

    pub(super) fn resolve_workspace_dispatch_area(
        &self,
        explicit: Option<&str>,
        map_ref: Option<&MapNodeRef>,
        worker_dispatch: Option<&str>,
    ) -> Option<String> {
        let catalog = self.workspace_area_catalog();
        if let Some(raw) = explicit.filter(|s| !s.trim().is_empty()) {
            return catalog.resolve(raw).map(|(id, _)| id);
        }
        if let Some(mref) = map_ref {
            if let Some(map) = self.staff.ws.maps.get(&mref.map_id) {
                let candidate = map
                    .nodes
                    .iter()
                    .find(|n| n.id == mref.node_id)
                    .and_then(|n| n.area_id.as_deref())
                    .or(map.area_id.as_deref());
                if let Some(id) = candidate.and_then(|raw| catalog.resolve(raw).map(|(id, _)| id)) {
                    return Some(id);
                }
            }
        }
        if let Some(dispatch) = worker_dispatch {
            if let Some(aid) = self.staff.ws.session_meta.as_ref().and_then(|meta| {
                meta.active_workers
                    .iter()
                    .find(|w| w.dispatch_id == dispatch)
                    .and_then(|w| w.area_id.clone())
            }) {
                return Some(aid);
            }
        }
        if let Some(composer_area) = self.staff.ws.composer_target_area_id.as_deref() {
            if let Some((id, _)) = catalog.resolve(composer_area) {
                return Some(id);
            }
        }
        let ids = catalog.valid_ids();
        (ids.len() == 1).then(|| ids[0].clone())
    }

    fn supersede_workspace_proposal(&mut self, proposal_id: u64) {
        if let Some(meta) = self.staff.ws.session_meta.as_mut() {
            if let Some(p) = meta
                .active_proposals
                .iter_mut()
                .find(|p| p.id == proposal_id)
            {
                p.superseded = true;
            }
        }
    }

    fn create_workspace_proposal(
        &mut self,
        ws_id: &str,
        spec: ProposalSpec,
        cx: &mut Context<Self>,
    ) -> u64 {
        if let Some(old_id) = spec.replaces {
            self.supersede_workspace_proposal(old_id);
        }
        let next_id = self
            .staff
            .ws
            .session_meta
            .as_ref()
            .and_then(|m| m.active_proposals.iter().map(|p| p.id).max())
            .unwrap_or(0)
            .saturating_add(1);
        let project_name = spec
            .area_id
            .as_deref()
            .and_then(|id| self.workspace_area_catalog().name_of(id).map(str::to_owned));
        let round = self.staff.ws.active_turn_round;
        let anchor_seq = self
            .staff
            .ws
            .session_meta
            .as_ref()
            .map(|m| m.last_message_seq.saturating_add(1));
        let proposal = StaffProposal {
            id: next_id,
            agent: if spec.agent.trim().is_empty() {
                "claude".to_owned()
            } else {
                spec.agent
            },
            title: spec.title.clone(),
            prompt: spec.prompt.clone(),
            why: spec.why.clone(),
            model: spec.model,
            approved: false,
            ignored: false,
            dispatch_id: None,
            round,
            auto: false,
            downgrade: spec.downgrade,
            superseded: false,
            target_worker: spec.target_worker,
            area_id: spec.area_id.clone(),
            project_name_snapshot: project_name.clone(),
            map_ref: spec.map_ref.clone(),
        };
        let updated_meta = self.staff.ws.session_meta.as_mut().map(|meta| {
            meta.active_proposals.push(proposal);
            meta.updated_at_ms = now_ms();
            meta.clone()
        });
        let updated_map = spec.map_ref.as_ref().and_then(|mref| {
            self.staff.ws.maps.get_mut(&mref.map_id).map(|map| {
                let _ = attach_proposal(map, &mref.node_id, next_id, now_ms());
                map.clone()
            })
        });
        if let Some(reply) = self.staff.ws.streaming_reply.as_mut() {
            reply.push_card(StaffPart::Proposal(next_id));
            self.staff.ws.remeasure_last_item();
        }
        let decision = DecisionRecord {
            id: format!("dec-{}", uuid::Uuid::new_v4().simple()),
            at_ms: now_ms(),
            desktop_workspace_id: ws_id.to_owned(),
            kind: DecisionKind::ProposalAdopted,
            actor: DecisionActor::Staff,
            state: DecisionState::Pending,
            area_id: spec.area_id,
            project_name: project_name.unwrap_or_default(),
            title: spec.title,
            detail: spec.why,
            card_id: None,
            dispatch_id: None,
            map_ref: spec.map_ref,
            target_ref: Some(format!("proposal:{next_id}")),
            anchor_message_seq: anchor_seq,
            autonomous: false,
            policy_key: None,
        };
        self.staff.ws.decisions.insert(0, decision.clone());
        if let Some(store) = self.workspace_session_store() {
            let bg_ws = ws_id.to_owned();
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
        next_id
    }

    pub(super) fn execute_workspace_history(
        &mut self,
        query: WorkspaceHistoryQuery,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        let WorkspaceHistoryQuery {
            ws_id,
            agent,
            worker,
            area_id,
            last,
            grep,
        } = query;
        let filter_area = area_id
            .as_deref()
            .and_then(|raw| self.workspace_area_catalog().resolve(raw).map(|(id, _)| id));
        for ((s_ws, s_area), entity) in &self.desktop_workspace.sessions {
            if s_ws != &ws_id {
                continue;
            }
            if let Some(target_area) = filter_area.as_deref() {
                if s_area != target_area {
                    continue;
                }
            }
            let found = {
                let project = entity.read(cx);
                if let Some(dispatch) = worker.as_deref() {
                    project.runtime.document.nodes().iter().find_map(|n| {
                        (project.runtime.staff_dispatch_id(n.id) == Some(dispatch)).then(|| {
                            let label = project
                                .agent_announcement_name(n.id)
                                .unwrap_or_else(|| dispatch.to_owned());
                            (n.id, label)
                        })
                    })
                } else if let Some(name) = agent.as_deref() {
                    project
                        .agent_roster_for_provider()
                        .into_iter()
                        .find(|e| e.name.eq_ignore_ascii_case(name))
                        .and_then(|e| e.active_node_id.map(|id| (id, e.name)))
                        .or_else(|| {
                            project.runtime.document.nodes().iter().find_map(|n| {
                                let label = project.agent_announcement_name(n.id)?;
                                label.eq_ignore_ascii_case(name).then_some((n.id, label))
                            })
                        })
                } else {
                    None
                }
            };
            if let Some((node_id, label)) = found {
                return entity.clone().update(cx, |project, cx| {
                    project.prepare_card_history_by_node(node_id, &label, last, grep, cx)
                });
            }
        }
        Err("no_card：当前工作空间未找到对应的运行中 Agent 卡片".to_owned())
    }

    pub(super) fn execute_workspace_report(
        &mut self,
        _text: String,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        cx.notify();
        json_task(json!({ "ok": true, "delivered": true }))
    }
}
