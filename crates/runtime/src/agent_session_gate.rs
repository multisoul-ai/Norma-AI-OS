//! 全 11 种智能体卡片统一的主会话 session_id 隔离门禁。
//!
//! 任意 Agent CLI 在本卡片 PTY 内派生的 sub-agent 或嵌套 CLI 进程都会继承
//! `NORMA_NODE_ID`。本门禁在事件进入完成判定与状态更新前统一分类：
//! - 放行主会话事件（`AcceptMain`）；
//! - 透传子代理跟踪与活跃期子会话工具活动（`AcceptSubagentActivity`，绝不覆写主会话绑定）；
//! - 拦截并记忆异源子会话的生命周期与闲时迟到事件（`Drop`）。

use crate::{AgentTaskState, Runtime};
use canvas::NodeId;
use norma::agent_hook::AgentHookEvent;
use serde_json::Value;

/// Agent Hook 事件经过主会话隔离门禁后的处理决策。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HookSessionGate {
    /// 属于主会话（或空闲态/显式切换的合法新主会话），按常规管线处理。
    AcceptMain,
    /// 属于 `SubagentStart`/`SubagentStop` 或活跃回合内的子会话工具活动，
    /// 进入完成判定器与轻量状态展示，但不得改写主会话绑定或触发终态。
    AcceptSubagentActivity,
    /// 属于异源子会话或嵌套 CLI 的生命周期/闲时迟到事件，直接丢弃。
    Drop,
}

impl Runtime {
    /// 卡片是否正处于活跃回合（等待回答、等待审批、思考或执行工具中）。
    pub fn is_agent_task_active(&self, node_id: NodeId) -> bool {
        matches!(
            self.agent_task_state(node_id),
            Some(
                AgentTaskState::Thinking
                    | AgentTaskState::RunningTool { .. }
                    | AgentTaskState::WaitingApproval { .. }
                    | AgentTaskState::WaitingQuestion
            )
        )
    }

    /// 按当前主会话绑定与忙闲状态对进入的 Hook 事件分类。
    /// `completion_busy` 表示完成判定账本上仍有未结清工作、确认窗口或开放回合。
    pub fn classify_agent_hook_session(
        &mut self,
        event: &AgentHookEvent,
        completion_busy: bool,
    ) -> HookSessionGate {
        let node_id = event.node_id;
        let bound = self.agent_session_id(node_id);
        let session_id = event.session_id.as_deref().filter(|sid| !sid.is_empty());

        if matches!(
            event.provider_event.as_str(),
            "SubagentStart" | "SubagentStop"
        ) {
            if let Some(sid) = session_id {
                if bound.as_deref().is_some_and(|current| current != sid) {
                    self.agent_session_bindings
                        .ignore_child_session(node_id, sid);
                }
            }
            return HookSessionGate::AcceptSubagentActivity;
        }

        let busy = self.is_agent_task_active(node_id) || completion_busy;
        let is_tool_activity = matches!(
            event.provider_event.as_str(),
            "PreToolUse" | "PostToolUse" | "PostToolUseFailure"
        );

        if has_explicit_subagent_marker(&event.raw_json) {
            if let Some(sid) = session_id {
                if bound.as_deref().is_some_and(|current| current != sid) {
                    self.agent_session_bindings
                        .ignore_child_session(node_id, sid);
                }
            }
            return if is_tool_activity && busy {
                HookSessionGate::AcceptSubagentActivity
            } else {
                HookSessionGate::Drop
            };
        }

        let Some(sid) = session_id else {
            return HookSessionGate::AcceptMain;
        };

        let Some(current) = bound.as_deref() else {
            return if self
                .agent_session_bindings
                .is_ignored_child_session(node_id, sid)
            {
                HookSessionGate::Drop
            } else {
                HookSessionGate::AcceptMain
            };
        };

        if current == sid {
            return HookSessionGate::AcceptMain;
        }

        // 到这里均为异源 session_id：绝不允许它在活跃期劫持主会话或制造伪完成。
        if event.provider_event == "SessionStart" {
            if self
                .agent_session_bindings
                .is_ignored_child_session(node_id, sid)
            {
                return HookSessionGate::Drop;
            }
            let explicit_switch = matches!(
                event.raw_json.get("source").and_then(Value::as_str),
                Some("clear" | "resume")
            );
            if explicit_switch || !busy {
                return HookSessionGate::AcceptMain;
            }
            self.agent_session_bindings
                .ignore_child_session(node_id, sid);
            return HookSessionGate::Drop;
        }

        if is_tool_activity {
            return if busy {
                HookSessionGate::AcceptSubagentActivity
            } else {
                HookSessionGate::Drop
            };
        }

        self.agent_session_bindings
            .ignore_child_session(node_id, sid);
        HookSessionGate::Drop
    }
}

fn has_explicit_subagent_marker(raw: &Value) -> bool {
    if raw
        .get("subagentType")
        .is_some_and(|value| !value.is_null() && value.as_str() != Some(""))
    {
        return true;
    }
    if raw.get("is_subagent").and_then(Value::as_bool) == Some(true)
        || raw.get("isSubagent").and_then(Value::as_bool) == Some(true)
    {
        return true;
    }
    [
        "parent_session_id",
        "parentSessionId",
        "parentID",
        "parent_id",
    ]
    .iter()
    .any(|key| {
        raw.get(*key)
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty())
    })
}
