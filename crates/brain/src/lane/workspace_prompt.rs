//! Layer 2 低分辨率知识地图索引 + 聚焦地图全貌注入 + Layer 3 `MessageIntent` 展开 + 单调 `seq` 游标与合并唤醒。

use crate::knowledge_map::compute_metrics;
use crate::session_store::segments::SessionMessageRecord;
use crate::session_store::StaffSessionMeta;
use norma::protocol::{
    parse_image_message, KnowledgeMap, MapNodeCategory, MessageIntent, NodeStatus, NodeWorkerState,
    ReplyTrigger, StaffPart, TaskMessage, Wish, WishStatus, WorkspaceProjectSummary,
};
use serde_json::{json, Value};
use std::path::Path;

/// 同一工作空间常驻会话的提示词增量游标：按单调 `seq` 与语义状态摘要防重复发送。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorkspacePromptCursor {
    pub last_seq: u64,
    pub state_digest: String,
}

/// 组装 Layer 2 / Layer 3 提示词所需的只读工作空间上下文。
pub struct WorkspacePromptInput<'a> {
    pub meta: &'a StaffSessionMeta,
    pub projects: &'a [WorkspaceProjectSummary],
    pub wishes: &'a [Wish],
    pub maps: &'a [KnowledgeMap],
    pub focused_map_id: Option<&'a str>,
    pub recent_records: &'a [SessionMessageRecord],
    pub invoked_skill: Option<&'a crate::skills::LoadedSkillInstruction>,
    pub norma_bin: &'a Path,
}

/// 轮换新会话（`previous == None`）发 Layer 1 + `memory_summary` + 最近 20 条对话 + 完整工作空间索引与聚焦图；
/// 同一会话后续轮次仅发 `seq > previous.last_seq` 的新增消息与发生变化的语义状态。
pub fn build_workspace_prompt(
    input: &WorkspacePromptInput<'_>,
    previous: Option<&WorkspacePromptCursor>,
) -> (String, WorkspacePromptCursor) {
    let focused_id = resolve_focused_map_id(input);
    let semantic_state = semantic_state_json(input, focused_id.as_deref());
    let latest_seq = input
        .recent_records
        .iter()
        .map(|r| r.seq)
        .max()
        .unwrap_or(input.meta.last_message_seq);
    let next_cursor = WorkspacePromptCursor {
        last_seq: latest_seq,
        state_digest: semantic_state.clone(),
    };

    if let Some(prev) = previous {
        let fresh: Vec<Value> = input
            .recent_records
            .iter()
            .filter(|rec| rec.seq > prev.last_seq)
            .filter(|rec| !matches!(rec.message, TaskMessage::Staff(_)))
            .filter_map(|rec| project_record(rec, input))
            .collect();
        let mut out = format!("新增消息：{}", json!(fresh));
        if let Some(intent_note) = latest_intent_guidance(input, prev.last_seq) {
            out.push_str("\n\n");
            out.push_str(&intent_note);
        }
        if semantic_state != prev.state_digest {
            out.push_str("\n\n状态变化：");
            out.push_str(&semantic_state);
        }
        return (out, next_cursor);
    }

    let system = super::staff::workspace_system_prompt(input.norma_bin);
    let dialogue: Vec<Value> = input
        .recent_records
        .iter()
        .filter(|rec| !matches!(&rec.message, TaskMessage::Staff(r) if r.is_running()))
        .filter_map(|rec| project_record(rec, input))
        .collect();
    let mut sections = vec![system];
    if !input.meta.memory_summary.trim().is_empty() {
        sections.push(format!(
            "## 长期记忆摘要\n{}",
            input.meta.memory_summary.trim()
        ));
    }
    sections.push(format!("## 工作空间实时状态\n{semantic_state}"));
    if !dialogue.is_empty() {
        sections.push(format!("## 最近对话窗口\n{}", json!(dialogue)));
    }
    if let Some(intent_note) = latest_intent_guidance(input, 0) {
        sections.push(intent_note);
    }
    (sections.join("\n\n"), next_cursor)
}

/// 提取本轮尚未消费的新鲜用户消息里的图片路径（严禁跨回合重复发送旧图片）。
pub fn fresh_user_image_paths(records: &[SessionMessageRecord], after_seq: u64) -> Vec<String> {
    let mut out = Vec::new();
    for rec in records.iter().filter(|r| r.seq > after_seq) {
        if let TaskMessage::User { text } = &rec.message {
            if let Some((_, paths)) = parse_image_message(text) {
                out.extend(paths);
            }
        }
    }
    out
}

/// 读取并校验新鲜用户消息里的图片字节（含 SHA-256 与 2MiB 上限），供后台 ACP 线程发送。
pub fn load_fresh_images(paths: &[String]) -> Vec<crate::acp::PromptImage> {
    super::staff_images::load_valid(paths)
}

/// 思考中排队的用户输入（保留 `MessageIntent` 与 `area_id`）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueuedUserInput {
    pub text: String,
    pub intent: Option<MessageIntent>,
    pub area_id: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PendingWakeQueue {
    pending_event: bool,
    queued_inputs: Vec<QueuedUserInput>,
}

impl PendingWakeQueue {
    pub fn record_wake(&mut self, trigger: ReplyTrigger) {
        if trigger == ReplyTrigger::Event {
            self.pending_event = true;
        }
    }

    pub fn push_user_input(&mut self, text: String) {
        self.push_user_request(text, None, None);
    }

    pub fn push_user_request(
        &mut self,
        text: String,
        intent: Option<MessageIntent>,
        area_id: Option<String>,
    ) {
        self.queued_inputs.push(QueuedUserInput {
            text,
            intent,
            area_id,
        });
    }

    /// 取出下一次合并唤醒；只要存在未消费用户消息或排队输入即优先 `ReplyTrigger::User`。
    pub fn take_next(&mut self, has_unconsumed_user_msg: bool) -> Option<ReplyTrigger> {
        let had_event = std::mem::take(&mut self.pending_event);
        if has_unconsumed_user_msg || !self.queued_inputs.is_empty() {
            return Some(ReplyTrigger::User);
        }
        had_event.then_some(ReplyTrigger::Event)
    }

    /// 用户点击「停止生成」或本轮结束时取出排队用户输入，但保留 `pending_event` 不吞后台唤醒。
    pub fn drain_queued_inputs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.queued_inputs)
            .into_iter()
            .map(|item| item.text)
            .collect()
    }

    pub fn pop_request(&mut self) -> Option<QueuedUserInput> {
        (!self.queued_inputs.is_empty()).then(|| self.queued_inputs.remove(0))
    }

    pub fn drain_queued_requests(&mut self) -> Vec<QueuedUserInput> {
        std::mem::take(&mut self.queued_inputs)
    }

    pub fn queued_count(&self) -> usize {
        self.queued_inputs.len()
    }

    pub fn contains_wish(&self, id: &str) -> bool {
        self.queued_inputs.iter().any(|item| {
            item.intent
                .as_ref()
                .and_then(MessageIntent::wish_id)
                .is_some_and(|wid| wid == id)
        })
    }

    pub fn contains_text(&self, needle: &str) -> bool {
        self.queued_inputs
            .iter()
            .any(|item| item.text.contains(needle))
    }

    pub fn clear(&mut self) {
        self.pending_event = false;
        self.queued_inputs.clear();
    }
}

fn resolve_focused_map_id(input: &WorkspacePromptInput<'_>) -> Option<String> {
    let available = |id: &str| {
        !input
            .wishes
            .iter()
            .any(|w| w.status == WishStatus::Archived && w.map_id.as_deref() == Some(id))
    };
    if let Some(explicit) = input.focused_map_id.filter(|id| available(id)) {
        return Some(explicit.to_owned());
    }
    for rec in input.recent_records.iter().rev() {
        match &rec.intent {
            Some(MessageIntent::ExpandFog { map_id, .. })
            | Some(MessageIntent::ApproveMap { map_id, .. }) => {
                if available(map_id) {
                    return Some(map_id.clone());
                }
            }
            Some(MessageIntent::ChartMap { wish_id })
            | Some(MessageIntent::AttachWish { wish_id })
            | Some(MessageIntent::InvokeSkill {
                wish_id: Some(wish_id),
                ..
            }) => {
                if let Some(map_id) = input
                    .wishes
                    .iter()
                    .find(|w| w.id == *wish_id && w.status != WishStatus::Archived)
                    .and_then(|w| w.map_id.clone())
                {
                    return Some(map_id);
                }
            }
            Some(MessageIntent::InvokeSkill { wish_id: None, .. }) | None => {}
        }
    }
    None
}

fn semantic_state_json(input: &WorkspacePromptInput<'_>, focused_map_id: Option<&str>) -> String {
    let wish_index: Vec<Value> = input
        .wishes
        .iter()
        .filter(|w| w.status != WishStatus::Archived)
        .map(|wish| {
            let map = wish
                .map_id
                .as_deref()
                .and_then(|id| input.maps.iter().find(|m| m.id == id));
            match map {
                Some(map) => {
                    let metrics = compute_metrics(map);
                    let frontier: Vec<Value> = map
                        .nodes
                        .iter()
                        .filter(|n| n.status == NodeStatus::Ready)
                        .map(|n| {
                            json!({
                                "id": n.id,
                                "title": n.title,
                                "category": n.category,
                                "actor": n.actor,
                                "area_id": n.area_id,
                            })
                        })
                        .collect();
                    let attention: Vec<Value> = map
                        .nodes
                        .iter()
                        .filter(|n| {
                            matches!(n.status, NodeStatus::WaitingHitl | NodeStatus::Failed)
                                || n.worker_state == Some(NodeWorkerState::FinishedPendingReview)
                        })
                        .map(|n| {
                            json!({
                                "id": n.id,
                                "title": n.title,
                                "status": n.status,
                                "worker_state": n.worker_state,
                            })
                        })
                        .collect();
                    let fogs: Vec<Value> = map
                        .nodes
                        .iter()
                        .filter(|n| {
                            n.category == MapNodeCategory::Fog && n.status != NodeStatus::Done
                        })
                        .map(|n| json!({"id": n.id, "title": n.title}))
                        .collect();
                    json!({
                        "wish_id": wish.id,
                        "title": wish.title,
                        "owner": wish.owner,
                        "status": wish.status,
                        "area_id": wish.area_id,
                        "map_id": map.id,
                        "map_rev": map.revision,
                        "execution_approved": map.execution_approved,
                        "default_agent": map.default_agent,
                        "destination_summary": map.destination_summary,
                        "remaining_count": metrics.remaining_count,
                        "frontier_nodes": frontier,
                        "attention_nodes": attention,
                        "fog_nodes": fogs,
                    })
                }
                None => json!({
                    "wish_id": wish.id,
                    "title": wish.title,
                    "owner": wish.owner,
                    "status": wish.status,
                    "area_id": wish.area_id,
                    "map_id": Value::Null,
                }),
            }
        })
        .collect();
    let focused_map = focused_map_id.and_then(|id| input.maps.iter().find(|m| m.id == id));
    let reusable_workers: Vec<Value> = input
        .meta
        .active_workers
        .iter()
        .filter(|w| {
            w.card_id.is_some() && matches!(w.phase, norma::protocol::WorkerPhase::Finished(_))
        })
        .map(|w| {
            json!({
                "dispatch_id": w.dispatch_id,
                "card_id": w.card_id,
                "area_id": w.area_id,
                "project_name": w.project_name_snapshot,
                "agent": w.agent,
                "engine": w.engine,
                "busy": false,
                "map_ref": w.map_ref,
            })
        })
        .collect();
    let archived_map_ids: std::collections::HashSet<&str> = input
        .wishes
        .iter()
        .filter(|w| w.status == WishStatus::Archived)
        .filter_map(|w| w.map_id.as_deref())
        .collect();
    let active_proposals: Vec<_> = input
        .meta
        .active_proposals
        .iter()
        .filter(|p| {
            p.map_ref
                .as_ref()
                .is_none_or(|r| !archived_map_ids.contains(r.map_id.as_str()))
        })
        .collect();
    json!({
        "desktop_workspace_id": input.meta.desktop_workspace_id,
        "workspace_projects": input.projects,
        "wishes_index": wish_index,
        "focused_map": focused_map,
        "active_proposals": active_proposals,
        "active_workers": input.meta.active_workers,
        "reusable_workers": reusable_workers,
        "active_questions": input.meta.active_questions,
        "policy_overrides": input.meta.policy_overrides,
    })
    .to_string()
}

fn project_record(rec: &SessionMessageRecord, input: &WorkspacePromptInput<'_>) -> Option<Value> {
    let body = match &rec.message {
        TaskMessage::User { text } => json!({"seq": rec.seq, "user": text, "intent": rec.intent}),
        TaskMessage::Staff(reply) if reply.is_running() => return None,
        TaskMessage::Staff(reply) => {
            let cards: Vec<Value> = reply
                .parts
                .iter()
                .filter_map(|part| match part {
                    StaffPart::Proposal(id) => Some(json!({"proposal": id})),
                    StaffPart::Question(id) => Some(json!({"question": id})),
                    StaffPart::MapUpdate(summary) => Some(json!({"map_update": summary})),
                    _ => None,
                })
                .collect();
            json!({"seq": rec.seq, "staff": reply.text(), "cards": cards})
        }
        TaskMessage::Answered { question_id } => {
            let q = input
                .meta
                .active_questions
                .iter()
                .find(|q| q.id == *question_id);
            let answer = q
                .map(|q| q.answer_text(&q.answers))
                .unwrap_or_else(|| "已回答".to_owned());
            json!({"seq": rec.seq, "answer": answer, "question": question_id})
        }
        other => json!({"seq": rec.seq, "event": other}),
    };
    Some(body)
}

fn latest_intent_guidance(input: &WorkspacePromptInput<'_>, after_seq: u64) -> Option<String> {
    // 仅采纳最新一条已完成幕僚回复之后的未消费用户意图，防止全量重建 prompt 时把旧轮 ExpandFog/ChartMap 泄漏到后续自由对话。
    let last_staff_seq = input
        .recent_records
        .iter()
        .rev()
        .find_map(|r| match &r.message {
            TaskMessage::Staff(reply) if !reply.is_running() => Some(r.seq),
            _ => None,
        })
        .unwrap_or(0);
    let effective_after = after_seq.max(last_staff_seq);
    let rec = input
        .recent_records
        .iter()
        .rev()
        .find(|r| r.seq > effective_after && r.intent.is_some())?;
    let intent = rec.intent.as_ref()?;
    if let Some(wid) = intent.wish_id() {
        if input
            .wishes
            .iter()
            .any(|w| w.id == wid && w.status == WishStatus::Archived)
        {
            return None;
        }
    }
    match intent {
        MessageIntent::ChartMap { wish_id } => {
            let wish = input.wishes.iter().find(|w| w.id == *wish_id);
            let area = wish
                .and_then(|w| w.area_id.as_deref())
                .unwrap_or("多项目/未指定");
            Some(format!(
                "## 本轮操作意图（ChartMap）\n用户要求为愿望 `{wish_id}`（项目：{area}）绘制推进图。单一成果且无中间关卡或关键未知时，只画 1 个 AI 成果节点和依赖它的验收终点。目标明确请直接调用 `norma brain map create --wish {wish_id}`；若关键边界不清，先用原生提问工具澄清 1–2 个问题。"
            ))
        }
        MessageIntent::ExpandFog {
            wish_id,
            map_id,
            fog_node_id,
        } => {
            let rev = input
                .maps
                .iter()
                .find(|m| m.id == *map_id)
                .map_or(1, |m| m.revision);
            Some(format!(
                "## 本轮操作意图（ExpandFog）\n用户请求拨开愿望 `{wish_id}` 的地图 `{map_id}`（当前 rev={rev}）中的迷雾节点 `{fog_node_id}`。结合上游结论只展开新确定的独立成果、关键问题和人工关卡。无需新增工作时用 `nodes=[]`、`exit_node_ids=[]` 和 `resolution_summary` 直接结案。调用 `norma brain map expand-fog {map_id} --rev {rev} --fog {fog_node_id}`。"
            ))
        }
        MessageIntent::AttachWish { wish_id } => Some(format!(
            "## 本轮关联愿望\n用户附带了愿望 `{wish_id}`，请结合其现有进度与地图上下文回复并在必要时更新地图。"
        )),
        MessageIntent::ApproveMap {
            wish_id,
            map_id,
            default_agent,
            model,
            effort,
        } => {
            let mut spec_parts = Vec::new();
            if let Some(a) = default_agent.as_deref() {
                spec_parts.push(format!("引擎 `{a}`"));
            }
            if let Some(m) = model.as_deref() {
                spec_parts.push(format!("模型 `{m}`"));
            }
            if let Some(e) = effort.as_deref() {
                spec_parts.push(format!("思考强度 `{e}`"));
            }
            let agent_hint = if spec_parts.is_empty() {
                String::new()
            } else {
                format!("（{}）", spec_parts.join(" / "))
            };
            Some(format!(
                "## 本轮操作意图（ApproveMap）\n用户已批准推进图 `{map_id}`（愿望 `{wish_id}`）{agent_hint}。请立即调用 `norma brain map worker start {map_id}` 启动本推进图唯一专属 ACP Worker（若已由宿主自动启动则确认状态并告知用户）；该 Worker 将自行按需拉起 subagent 并行推进全部就绪 `actor=ai` 节点并实时更新推进图，遇到 `actor=hitl`/`me` 或终点关卡时停下向你交卷回报。"
            ))
        }
        MessageIntent::InvokeSkill {
            skill_name,
            wish_id,
            ..
        } => {
            let loaded = input.invoked_skill.filter(|s| s.name == *skill_name)?;
            Some(crate::skills::invocation::format_skill_guidance(
                skill_name,
                loaded,
                wish_id.as_deref(),
            ))
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/workspace_prompt_tests.rs"]
mod tests;
