//! 全 CLI 回合完成判定：工作账本 + 确认窗口。
//!
//! `Stop` / `turn/completed` 只表示当前回合结束。后台任务、子 Agent 或 CLI 尚未完全空闲
//! （如 Antigravity `fullyIdle=false`）时保持 Thinking，确认窗口安静结束后才发出可被下游当成 Done 的终态。

use super::AgentHookEvent;
use crate::protocol::{AgentProfile, NodeId};
use std::collections::{HashMap, HashSet};

mod extract;
mod grok;

pub use extract::prompt_is_only_settled_task_notification;
use extract::{
    background_task_ids, first_string, is_completion_stop_event, is_immediate_terminal_event,
    is_task_stop, prompt_text, provider_reports_not_idle, response_work_id, run_in_background,
    settled_notification_ids, string_at, subagent_work_id, task_stop_id,
};
use grok::{is_grok_main_turn_event, is_idle_prompt, is_stale_turn_report};

/// 空账本的 `Stop` 之后，还要安静这么久才确认完成。
/// 取证里子 Agent 的 task-notification 比空 `Stop` 晚 36ms，800ms 能吃掉这个间隔。
pub const CONFIRMATION_WINDOW_MS: u64 = 800;
/// 账本一直非空时的最长等待。30 分钟 = 30 * 60 * 1000。
pub const BACKGROUND_WAIT_LIMIT_MS: u64 = 30 * 60 * 1000;
/// 进程探针只能延后确认，且同一窗口最多延后这么多次。
pub const MAX_PROCESS_DEFERRALS: u8 = 3;

#[derive(Clone, Debug, PartialEq)]
pub enum CompletionAction {
    /// 按原始事件映射状态（非完成型 Stop，或立即终态事件）。
    Forward(AgentHookEvent),
    /// 回合结束尚未确认。调用方把卡片保持在 Thinking，且不发完成副作用。
    KeepThinking { event: AgentHookEvent },
    /// 窗口结束，或后台等待超时。`event` 仍是原来的完成事件。
    Confirm {
        event: AgentHookEvent,
        background_unsettled: bool,
    },
    /// 确认窗口开始时查一次本回合新后代。只用于延后，不能单独决定完成。
    ProbeProcesses { node_id: NodeId, since_unix_ms: u64 },
}

#[derive(Debug, Default)]
struct PendingWindow {
    since_ms: u64,
}

#[derive(Debug, Default)]
struct NodeLedger {
    /// 后台命令/异步工具与 `background_tasks` 快照的开放 work id。
    open_tasks: HashSet<String>,
    /// `SubagentStart` 登记的活跃子 Agent，与 `open_tasks` 分桶，避免空快照误清并发子 Agent。
    open_subagents: HashSet<String>,
    /// 无可识别 ID 的 `SubagentStart` 计数，由无 ID `SubagentStop` 递减。
    anonymous_subagents: u32,
    /// CLI 在 Stop 中显式报告仍有后台任务未完成（如 Antigravity `fullyIdle=false`）。
    provider_not_idle: bool,
    /// tool_use_id → 账本里的 work id。notification 两种 id 都能删。
    aliases: HashMap<String, String>,
    pending: Option<PendingWindow>,
    turn_ended: bool,
    /// 第一次「Stop 且账本非空」的时间。集合仍非空时不重置，变空才清。
    unsettled_since_ms: Option<u64>,
    last_prompt_unix_ms: Option<u64>,
    deferrals: u8,
    stashed_stop: Option<AgentHookEvent>,
    /// 已 UserPromptSubmit、尚未发出终态。Grok idle_prompt 兜底与繁忙判定都依赖此标志。
    turn_open: bool,
    /// Grok 当前回合的 promptId，用于丢弃上一回合迟到的结束报告。
    prompt_id: Option<String>,
}

impl NodeLedger {
    fn has_open_work(&self) -> bool {
        !self.open_tasks.is_empty()
            || !self.open_subagents.is_empty()
            || self.anonymous_subagents > 0
            || self.provider_not_idle
    }
}

#[derive(Debug, Default)]
pub struct CompletionJudge {
    nodes: HashMap<NodeId, NodeLedger>,
}

impl CompletionJudge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&mut self, event: &AgentHookEvent, now_ms: u64) -> Vec<CompletionAction> {
        if event.profile == AgentProfile::Grok && !is_grok_main_turn_event(event) {
            return Vec::new();
        }
        if is_stale_turn_report(self.nodes.get(&event.node_id), event) {
            return Vec::new();
        }
        if event.provider_event == "SessionEnd" {
            return self.on_session_end(event);
        }
        if is_immediate_terminal_event(event) {
            self.nodes.remove(&event.node_id);
            return vec![CompletionAction::Forward(event.clone())];
        }
        if is_completion_stop_event(event) {
            return self.on_stop(event, now_ms);
        }
        match event.provider_event.as_str() {
            // 观察型事件不是回合活动：Grok 的 task_complete Notification 常晚于 Stop 到达，
            // 若作废确认窗口，卡片会永久停在运行中。
            "Notification" if is_idle_prompt(event) => self.on_idle_prompt(event),
            "Notification" | "PreCompact" | "PostCompact" => {
                vec![CompletionAction::Forward(event.clone())]
            }
            // InfCode 的 TurnEnd 只报告回合边界，晚于 Stop 时也要保留原确认窗口和回复。
            "TurnEnd" if event.profile == AgentProfile::InfCode => {
                vec![CompletionAction::Forward(event.clone())]
            }
            "SubagentStop" => self.on_subagent_stop(event),
            "SubagentStart" => {
                self.register_subagent(event);
                self.note_activity(event.node_id, now_ms);
                vec![CompletionAction::Forward(event.clone())]
            }
            "PostToolUse" => {
                self.on_post_tool(event);
                self.note_activity(event.node_id, now_ms);
                vec![CompletionAction::Forward(event.clone())]
            }
            "UserPromptSubmit" => {
                self.on_prompt(event, now_ms);
                self.note_activity(event.node_id, now_ms);
                vec![CompletionAction::Forward(event.clone())]
            }
            _ => {
                self.note_activity(event.node_id, now_ms);
                vec![CompletionAction::Forward(event.clone())]
            }
        }
    }

    pub fn poll(&mut self, now_ms: u64) -> Vec<CompletionAction> {
        let ids: Vec<NodeId> = self.nodes.keys().copied().collect();
        let mut actions = Vec::new();
        for id in ids {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            let window_due = node.pending.as_ref().is_some_and(|pending| {
                now_ms >= pending.since_ms.saturating_add(CONFIRMATION_WINDOW_MS)
            });
            let timeout_due = node.turn_ended
                && node.has_open_work()
                && node
                    .unsettled_since_ms
                    .is_some_and(|since| now_ms >= since.saturating_add(BACKGROUND_WAIT_LIMIT_MS));
            if window_due {
                if let Some(action) = self.take_confirm(id, false) {
                    actions.push(action);
                }
            } else if timeout_due {
                if let Some(action) = self.take_confirm(id, true) {
                    actions.push(action);
                }
            }
        }
        actions
    }

    /// 探针晚到且窗口已结束时直接丢掉，不能把已确认的 Done 撤掉。
    pub fn note_process_probe(
        &mut self,
        node_id: NodeId,
        found: bool,
        now_ms: u64,
    ) -> Vec<CompletionAction> {
        let Some(node) = self.nodes.get_mut(&node_id) else {
            return Vec::new();
        };
        if node.pending.is_none() || !found || node.deferrals >= MAX_PROCESS_DEFERRALS {
            return Vec::new();
        }
        node.deferrals = node.deferrals.saturating_add(1);
        if let Some(pending) = node.pending.as_mut() {
            pending.since_ms = now_ms;
        }
        match node.last_prompt_unix_ms {
            Some(since_unix_ms) => vec![CompletionAction::ProbeProcesses {
                node_id,
                since_unix_ms,
            }],
            None => Vec::new(),
        }
    }

    /// 进程退出或主会话主动切换：清空账本，不补发 Done。
    pub fn abandon(&mut self, node_id: NodeId) {
        self.nodes.remove(&node_id);
    }

    pub fn tracked_nodes(&self) -> Vec<NodeId> {
        self.nodes.keys().copied().collect()
    }

    /// 节点是否仍有开放工作、待确认窗口或进行中的回合。
    pub fn is_node_busy(&self, node_id: NodeId) -> bool {
        self.nodes
            .get(&node_id)
            .is_some_and(|node| node.has_open_work() || node.pending.is_some() || node.turn_open)
    }

    fn on_stop(&mut self, event: &AgentHookEvent, now_ms: u64) -> Vec<CompletionAction> {
        let decision = {
            let node = self.ledger(event.node_id);
            node.provider_not_idle = provider_reports_not_idle(event).unwrap_or(false);
            // stop_hook_active 的最后一次 Stop 也是 true；续跑轮次的活动会作废窗口。
            // 快照只替换 open_tasks，绝不清掉 open_subagents，避免空数组误清并发子 Agent。
            if let Some(ids) = background_task_ids(&event.raw_json) {
                replace_open_tasks(node, ids);
            }
            node.turn_ended = true;
            node.stashed_stop = Some(event.clone());
            if !node.has_open_work() {
                node.unsettled_since_ms = None;
                node.deferrals = 0;
                node.pending = Some(PendingWindow { since_ms: now_ms });
                StopDecision::Window {
                    probe_since: node.last_prompt_unix_ms,
                }
            } else {
                node.pending = None;
                if node.unsettled_since_ms.is_none() {
                    node.unsettled_since_ms = Some(now_ms);
                }
                let since = node.unsettled_since_ms.unwrap_or(now_ms);
                if now_ms >= since.saturating_add(BACKGROUND_WAIT_LIMIT_MS) {
                    StopDecision::Timeout
                } else {
                    StopDecision::Hold
                }
            }
        };
        match decision {
            StopDecision::Hold => vec![CompletionAction::KeepThinking {
                event: event.clone(),
            }],
            StopDecision::Window { probe_since } => {
                let mut actions = vec![CompletionAction::KeepThinking {
                    event: event.clone(),
                }];
                if let Some(since_unix_ms) = probe_since {
                    actions.push(CompletionAction::ProbeProcesses {
                        node_id: event.node_id,
                        since_unix_ms,
                    });
                }
                actions
            }
            StopDecision::Timeout => self.take_confirm(event.node_id, true).into_iter().collect(),
        }
    }

    fn on_subagent_stop(&mut self, event: &AgentHookEvent) -> Vec<CompletionAction> {
        let node = self.ledger(event.node_id);
        let sub_id = subagent_work_id(event);
        let snapshot = background_task_ids(&event.raw_json);
        if let Some(id) = sub_id.as_deref() {
            node.open_subagents.remove(id);
            let still_in_snapshot = snapshot.as_ref().is_some_and(|ids| ids.contains(id));
            if !still_in_snapshot {
                remove_task_work(node, id);
            }
        } else {
            node.anonymous_subagents = node.anonymous_subagents.saturating_sub(1);
        }
        if let Some(ids) = snapshot {
            // 只并入仍在运行的后台任务，避免子代理附带的空快照误清兄弟子代理或父级后台任务。
            node.open_tasks.extend(ids);
        }
        node.pending = None;
        if !node.has_open_work() {
            node.turn_ended = false;
            node.unsettled_since_ms = None;
        }
        vec![CompletionAction::Forward(event.clone())]
    }

    fn on_post_tool(&mut self, event: &AgentHookEvent) {
        let node = self.ledger(event.node_id);
        if is_task_stop(event.tool_name.as_deref()) {
            if let Some(task_id) = task_stop_id(&event.raw_json) {
                remove_work(node, &task_id);
            }
            return;
        }
        if !run_in_background(&event.raw_json) {
            return;
        }
        let tool_use_id = string_at(&event.raw_json, "tool_use_id");
        let work_id = response_work_id(&event.raw_json).or_else(|| tool_use_id.clone());
        let Some(work_id) = work_id else {
            return;
        };
        node.open_tasks.insert(work_id.clone());
        if let Some(tool_use_id) = tool_use_id {
            if tool_use_id != work_id {
                node.aliases.insert(tool_use_id, work_id);
            }
        }
    }

    fn on_prompt(&mut self, event: &AgentHookEvent, now_ms: u64) {
        let node = self.ledger(event.node_id);
        node.last_prompt_unix_ms = Some(now_ms);
        node.turn_open = true;
        node.provider_not_idle = false;
        node.prompt_id = string_at(&event.raw_json, "promptId");
        if let Some(prompt) = prompt_text(&event.raw_json) {
            for id in settled_notification_ids(&prompt) {
                remove_work(node, &id);
            }
        }
    }

    /// Grok 有几种回合不发 Stop（stop hook 未跑完、退出时报告被丢）。idle_prompt
    /// 在会话安静约 1 分钟后发出，开放回合且账本已空时用它收尾。
    fn on_idle_prompt(&mut self, event: &AgentHookEvent) -> Vec<CompletionAction> {
        let open_turn = self
            .nodes
            .get(&event.node_id)
            .is_some_and(|node| node.turn_open && !node.has_open_work());
        if !open_turn {
            return Vec::new();
        }
        if let Some(action) = self.take_confirm(event.node_id, false) {
            return vec![action];
        }
        let node = self.ledger(event.node_id);
        node.turn_open = false;
        node.pending = None;
        vec![CompletionAction::Forward(event.clone())]
    }

    fn register_subagent(&mut self, event: &AgentHookEvent) {
        let node = self.ledger(event.node_id);
        if let Some(agent_id) = subagent_work_id(event) {
            node.open_subagents.insert(agent_id);
        } else {
            node.anonymous_subagents = node.anonymous_subagents.saturating_add(1);
        }
    }

    /// 空账本上的活动作废确认窗口。账本仍非空时保留「回合已结束」，
    /// 若空 Stop 把超时时钟清掉，迟到登记从现在重新武装 30 分钟。
    fn note_activity(&mut self, node_id: NodeId, now_ms: u64) {
        let Some(node) = self.nodes.get_mut(&node_id) else {
            return;
        };
        node.pending = None;
        if !node.has_open_work() {
            node.turn_ended = false;
            return;
        }
        if node.turn_ended && node.unsettled_since_ms.is_none() {
            node.unsettled_since_ms = Some(now_ms);
        }
    }

    /// `claude -p` 等 CLI 在最终空 Stop 后很快发 SessionEnd，落在 800ms 窗口内。
    /// 账本已空时先确认成功，再转发结束。账本非空则只清空，不补成功。
    fn on_session_end(&mut self, event: &AgentHookEvent) -> Vec<CompletionAction> {
        let quiet = self.nodes.get(&event.node_id).is_some_and(|node| {
            node.pending.is_some() && !node.has_open_work() && node.stashed_stop.is_some()
        });
        let mut actions = Vec::new();
        if quiet {
            if let Some(action) = self.take_confirm(event.node_id, false) {
                actions.push(action);
            }
        }
        self.nodes.remove(&event.node_id);
        actions.push(CompletionAction::Forward(event.clone()));
        actions
    }

    fn ledger(&mut self, node_id: NodeId) -> &mut NodeLedger {
        self.nodes.entry(node_id).or_default()
    }

    fn take_confirm(
        &mut self,
        node_id: NodeId,
        background_unsettled: bool,
    ) -> Option<CompletionAction> {
        let node = self.nodes.get_mut(&node_id)?;
        let event = node.stashed_stop.clone()?;
        node.pending = None;
        node.turn_ended = false;
        node.unsettled_since_ms = None;
        node.open_tasks.clear();
        node.open_subagents.clear();
        node.anonymous_subagents = 0;
        node.provider_not_idle = false;
        node.aliases.clear();
        node.deferrals = 0;
        node.stashed_stop = None;
        node.turn_open = false;
        Some(CompletionAction::Confirm {
            event,
            background_unsettled,
        })
    }
}

enum StopDecision {
    Hold,
    Window { probe_since: Option<u64> },
    Timeout,
}

fn replace_open_tasks(node: &mut NodeLedger, ids: HashSet<String>) {
    node.open_tasks = ids;
    node.aliases
        .retain(|_, target| node.open_tasks.contains(target));
    if !node.has_open_work() {
        node.unsettled_since_ms = None;
    }
}

fn remove_task_work(node: &mut NodeLedger, id: &str) {
    let canonical = node
        .aliases
        .get(id)
        .cloned()
        .unwrap_or_else(|| id.to_string());
    node.open_tasks.remove(&canonical);
    node.open_tasks.remove(id);
    node.aliases
        .retain(|alias, target| alias != id && target != &canonical && target != id);
    if !node.has_open_work() {
        node.unsettled_since_ms = None;
    }
}

fn remove_work(node: &mut NodeLedger, id: &str) {
    let canonical = node
        .aliases
        .get(id)
        .cloned()
        .unwrap_or_else(|| id.to_string());
    node.open_subagents.remove(&canonical);
    node.open_subagents.remove(id);
    remove_task_work(node, id);
}
