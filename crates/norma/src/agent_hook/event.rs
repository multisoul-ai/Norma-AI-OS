use super::{profile_for_source, AgentHookError, AgentHookEvent, AgentHookTaskState, HookSource};
use crate::protocol::AgentProfile;
use crate::protocol::NodeId;
use serde_json::Value;

pub fn parse_hook_event(
    source: HookSource,
    node_id: NodeId,
    raw_json: Value,
) -> Result<AgentHookEvent, AgentHookError> {
    let provider_event = string_field(&raw_json, "hook_event_name")
        .or_else(|| string_field(&raw_json, "hookEventName"))
        .or_else(|| string_field(&raw_json, "event_name"))
        .ok_or(AgentHookError::MissingEventName)?;
    let provider_event = normalize_provider_event(source, provider_event, &raw_json);
    Ok(AgentHookEvent {
        control_run_id: string_field(&raw_json, "_norma_control_run_id"),
        node_id,
        profile: profile_for_source(source),
        provider_event,
        session_id: provider_session_id(source, &raw_json),
        turn_id: provider_turn_id(source, &raw_json),
        tool_name: string_field(&raw_json, "tool_name")
            .or_else(|| string_field(&raw_json, "toolName"))
            .or_else(|| {
                raw_json
                    .get("toolCall")
                    .and_then(|call| string_field(call, "name"))
            }),
        message: string_field(&raw_json, "message")
            .or_else(|| string_field(&raw_json, "error"))
            .or_else(|| string_field(&raw_json, "reason"))
            .or_else(|| {
                (source == HookSource::Kimi)
                    .then(|| string_field(&raw_json, "error_message"))
                    .flatten()
            }),
        raw_json,
    })
}

fn provider_session_id(source: HookSource, raw_json: &Value) -> Option<String> {
    if source == HookSource::Antigravity {
        return string_field(raw_json, "conversationId")
            .or_else(|| string_field(raw_json, "session_id"));
    }
    if source == HookSource::Cursor {
        string_field(raw_json, "conversation_id")
            .or_else(|| string_field(raw_json, "session_id"))
            .or_else(|| string_field(raw_json, "sessionId"))
    } else {
        string_field(raw_json, "session_id").or_else(|| string_field(raw_json, "sessionId"))
    }
}

fn provider_turn_id(source: HookSource, raw_json: &Value) -> Option<String> {
    if source == HookSource::Cursor {
        return string_field(raw_json, "generation_id")
            .or_else(|| string_field(raw_json, "turn_id"))
            .or_else(|| string_field(raw_json, "turnId"));
    }
    string_field(raw_json, "turn_id")
        .or_else(|| string_field(raw_json, "turnId"))
        .or_else(|| {
            (source == HookSource::Claude)
                .then(|| string_field(raw_json, "prompt_id"))
                .flatten()
        })
}

pub fn task_state_for_provider_event(event: &AgentHookEvent) -> Option<AgentHookTaskState> {
    match event.provider_event.as_str() {
        "SessionStart" => Some(AgentHookTaskState::Ready),
        "UserPromptSubmit" => Some(AgentHookTaskState::Thinking),
        // OpenCode 2 表单只改变投影；真正的等待回答由 runtime 在表单关闭前按住。
        "QuestionRequest" | "QuestionSettled" if event.profile == AgentProfile::OpenCode => {
            Some(AgentHookTaskState::Thinking)
        }
        "PreToolUse" => Some(AgentHookTaskState::RunningTool {
            tool_name: event.tool_name.clone(),
        }),
        // Kimi 专有：审批结果（批准或拒绝）回到思考；Esc 中断等同一轮结束。
        "PermissionResult" if event.profile == AgentProfile::Kimi => {
            Some(AgentHookTaskState::Thinking)
        }
        "Interrupt" if event.profile == AgentProfile::Kimi => Some(AgentHookTaskState::Done),
        "PostToolUse" | "SubagentStop" => Some(AgentHookTaskState::Thinking),
        "PermissionRequest" => Some(AgentHookTaskState::WaitingApproval {
            tool_name: event.tool_name.clone(),
        }),
        "PostToolUseFailure" | "PermissionDenied" => Some(AgentHookTaskState::Thinking),
        "StopFailure" => Some(AgentHookTaskState::Failed {
            message: event
                .message
                .clone()
                .unwrap_or_else(|| event.provider_event.clone()),
        }),
        "turn/completed" if event.profile == AgentProfile::Codex => {
            match event.raw_json["turn"]["status"].as_str()? {
                "completed" => Some(AgentHookTaskState::Done),
                "interrupted" => Some(AgentHookTaskState::Ended),
                "failed" => Some(AgentHookTaskState::Failed {
                    message: event
                        .message
                        .clone()
                        .unwrap_or_else(|| "Codex turn failed".into()),
                }),
                _ => None,
            }
        }
        "Stop" if event.profile == AgentProfile::Antigravity => {
            super::antigravity::stop_state(event)
        }
        "PreInvocation" | "PostInvocation" if event.profile == AgentProfile::Antigravity => {
            Some(AgentHookTaskState::Thinking)
        }
        "Stop" => Some(AgentHookTaskState::Done),
        // Grok 回合未完成（Ctrl+C、拒绝权限、max_turns 等）时发它，代替 Stop。
        "StopCancelled" if event.profile == AgentProfile::Grok => Some(AgentHookTaskState::Ended),
        // 完成判定只在开放回合且无 Stop 时放行它，作为漏报 Stop 的兜底。
        "Notification"
            if event.profile == AgentProfile::Grok
                && event.raw_json["notificationType"].as_str() == Some("idle_prompt") =>
        {
            Some(AgentHookTaskState::Done)
        }
        "SessionEnd" => Some(AgentHookTaskState::Ended),
        "SubagentStart" => Some(AgentHookTaskState::RunningTool {
            tool_name: Some("subagent".to_string()),
        }),
        _ => None,
    }
}

pub fn hook_events_for_source(source: HookSource) -> &'static [&'static str] {
    match source {
        HookSource::Claude => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PermissionRequest",
            "PostToolUseFailure",
            "StopFailure",
            "Stop",
            "SessionEnd",
            "SubagentStart",
            "SubagentStop",
        ],
        HookSource::Codex => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PermissionRequest",
            "Stop",
            "SubagentStart",
            "SubagentStop",
        ],
        HookSource::Cursor => &[
            "sessionStart",
            "beforeSubmitPrompt",
            "preToolUse",
            "postToolUse",
            "postToolUseFailure",
            "subagentStart",
            "subagentStop",
            "stop",
            "sessionEnd",
        ],
        HookSource::Grok => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
            "PermissionDenied",
            "Notification",
            "Stop",
            "StopFailure",
            "StopCancelled",
            "SessionEnd",
            "SubagentStart",
            "SubagentStop",
            "PreCompact",
            "PostCompact",
        ],
        HookSource::Kimi => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
            "PermissionRequest",
            "PermissionResult",
            "Stop",
            "StopFailure",
            "Interrupt",
            "SessionEnd",
            "SubagentStart",
            "SubagentStop",
        ],
        HookSource::OpenCode => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
            "Stop",
            "StopFailure",
            "SessionEnd",
            "SubagentStart",
            "SubagentStop",
        ],
        HookSource::Pi => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
            "Stop",
            "StopFailure",
            "SessionEnd",
        ],
        // InfCode hooks-runtime（settings.json）文档事件：含 PermissionRequest / Subagent* /
        // Turn*；无 OpenCode 插件侧的 StopFailure。证据见 docs/research/2026-10-19-infcode.md。
        HookSource::InfCode => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
            "PermissionRequest",
            "Stop",
            "SessionEnd",
            "SubagentStart",
            "SubagentStop",
            "TurnStart",
            "TurnEnd",
        ],
        HookSource::Hermes => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PermissionRequest",
            "Stop",
            "StopFailure",
            "SessionEnd",
            "SubagentStart",
            "SubagentStop",
        ],
        // agy 1.5.21 hooks.md：这 6 个事件。PreInvocation 对应提交提示，没有 UserPromptSubmit。
        HookSource::Antigravity => &[
            "SessionStart",
            "PreInvocation",
            "PreToolUse",
            "PostToolUse",
            "PostInvocation",
            "Stop",
        ],
        // 实测 ZCode 恰好 7 个事件，无 SessionEnd/StopFailure，见 docs/research/2026-10-18-zcode.md。
        HookSource::ZCode => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PermissionRequest",
            "PostToolUse",
            "PostToolUseFailure",
            "Stop",
        ],
    }
}

fn normalize_provider_event(
    source: HookSource,
    provider_event: String,
    raw_json: &Value,
) -> String {
    // agy 仅在回合首次模型调用（invocationNum == 0 或 protojson 省略默认值 0）时视为
    // UserPromptSubmit；工具续跑（invocationNum > 0）保持 PreInvocation，避免反复重开播报轮次。
    if source == HookSource::Antigravity
        && provider_event == "PreInvocation"
        && raw_json
            .get("invocationNum")
            .and_then(Value::as_u64)
            .is_none_or(|num| num == 0)
    {
        return "UserPromptSubmit".to_string();
    }
    if source != HookSource::Cursor {
        return provider_event;
    }
    match provider_event.as_str() {
        "sessionStart" => "SessionStart",
        "beforeSubmitPrompt" => "UserPromptSubmit",
        "preToolUse" => "PreToolUse",
        "postToolUse" => "PostToolUse",
        "postToolUseFailure" => "PostToolUseFailure",
        "subagentStart" => "SubagentStart",
        "subagentStop" => "SubagentStop",
        "stop" => "Stop",
        "sessionEnd" => "SessionEnd",
        _ => return provider_event,
    }
    .to_string()
}

/// Full user prompt. Title display uses [`extract_prompt_text`], which truncates at 60 chars.
pub fn raw_prompt_text(raw_json: &Value) -> Option<String> {
    ["prompt", "message", "user_message"]
        .iter()
        .find_map(|key| string_field(raw_json, key))
        .or_else(|| super::kimi::kimi_prompt_text(raw_json))
        .or_else(|| string_field(raw_json, "lastUserInput"))
}

/// Extract user prompt text from a UserPromptSubmit raw_json.
/// Tries keys in order: "prompt", "message", "user_message".
/// Truncates to 60 chars (by char count) and appends "…" if longer.
pub fn extract_prompt_text(raw_json: &Value) -> Option<String> {
    let text = raw_prompt_text(raw_json)?;
    if text.chars().count() <= 60 {
        Some(text)
    } else {
        let truncated: String = text.chars().take(60).collect();
        Some(format!("{truncated}…"))
    }
}

/// 用未截断的 prompt 判断是不是纯已结清通知。60 字标题截断会吃掉闭合标签。
pub fn user_prompt_is_only_settled_task_notification(raw_json: &Value) -> bool {
    raw_prompt_text(raw_json)
        .as_deref()
        .is_some_and(super::prompt_is_only_settled_task_notification)
}

fn string_field(raw: &Value, field: &str) -> Option<String> {
    raw.get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
#[path = "../../tests/unit/agent_hook_event_tests.rs"]
mod tests;
