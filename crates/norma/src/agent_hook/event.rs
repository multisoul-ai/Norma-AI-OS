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
    let provider_event = normalize_provider_event(source, provider_event);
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
        ],
        HookSource::OpenCode | HookSource::Pi => &[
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

fn normalize_provider_event(source: HookSource, provider_event: String) -> String {
    // agy 用 PreInvocation 提交提示。标题、派活确认和账本都只认 UserPromptSubmit。
    if source == HookSource::Antigravity && provider_event == "PreInvocation" {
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
mod tests {
    use super::*;
    use serde_json::json;

    /// Agent 启动事件：Claude、Codex、Cursor、OpenCode 都必须归一化为 Ready。
    ///
    /// 数据构造（含关键数值的推导过程）：
    ///   provider 数 = 4；每个 provider 各构造 1 个启动事件；
    ///   Claude/Codex/OpenCode 使用 `SessionStart`，Cursor 使用原生 `sessionStart`；
    ///   node_id 依次为 1、2、3、4，避免不同 provider 的事件互相混淆。
    ///
    /// 执行过程（逐步说明系统如何处理）：
    ///   1. 分别解析四种 provider 的原生启动事件；
    ///   2. Cursor 的小写事件名被归一化为 `SessionStart`；
    ///   3. 将四个标准事件分别映射为 Agent task state。
    ///
    /// 预期结果：
    ///   - 正断言：四种 provider 都分别得到 Ready；
    ///   - 负断言：任何启动事件都不应误映射为 Thinking。
    #[test]
    fn session_start_from_every_agent_provider_maps_to_ready() {
        let claude = parse_hook_event(
            HookSource::Claude,
            1,
            json!({"hook_event_name": "SessionStart", "session_id": "claude-1"}),
        )
        .expect("Claude SessionStart 应可解析");
        let codex = parse_hook_event(
            HookSource::Codex,
            2,
            json!({"hook_event_name": "SessionStart", "session_id": "codex-2"}),
        )
        .expect("Codex SessionStart 应可解析");
        let cursor = parse_hook_event(
            HookSource::Cursor,
            3,
            json!({"hook_event_name": "sessionStart", "conversation_id": "cursor-3"}),
        )
        .expect("Cursor sessionStart 应可解析");
        let opencode = parse_hook_event(
            HookSource::OpenCode,
            4,
            json!({"hook_event_name": "SessionStart", "session_id": "opencode-4"}),
        )
        .expect("OpenCode SessionStart 应可解析");

        assert_eq!(
            task_state_for_provider_event(&claude),
            Some(AgentHookTaskState::Ready),
            "Claude SessionStart 应映射为 Ready"
        );
        assert_eq!(
            task_state_for_provider_event(&codex),
            Some(AgentHookTaskState::Ready),
            "Codex SessionStart 应映射为 Ready"
        );
        assert_eq!(
            task_state_for_provider_event(&cursor),
            Some(AgentHookTaskState::Ready),
            "Cursor sessionStart 应归一化并映射为 Ready"
        );
        assert_eq!(
            task_state_for_provider_event(&opencode),
            Some(AgentHookTaskState::Ready),
            "OpenCode SessionStart 应映射为 Ready"
        );
        assert_ne!(
            task_state_for_provider_event(&claude),
            Some(AgentHookTaskState::Thinking),
            "Claude 启动事件不得误映射为 Thinking"
        );
        assert_ne!(
            task_state_for_provider_event(&codex),
            Some(AgentHookTaskState::Thinking),
            "Codex 启动事件不得误映射为 Thinking"
        );
        assert_ne!(
            task_state_for_provider_event(&cursor),
            Some(AgentHookTaskState::Thinking),
            "Cursor 启动事件不得误映射为 Thinking"
        );
        assert_ne!(
            task_state_for_provider_event(&opencode),
            Some(AgentHookTaskState::Thinking),
            "OpenCode 启动事件不得误映射为 Thinking"
        );
    }

    /// extract_prompt_text: UserPromptSubmit raw_json 中有 "prompt" 字段时返回截断后的文本。
    ///
    /// 数据构造：
    ///   raw_json = {"prompt": "帮我重构 user_service.rs 的错误处理逻辑"}（26字，< 60）
    ///   raw_json_long: prompt 为 70 字的字符串
    ///
    /// 执行过程：
    ///   1. 调用 extract_prompt_text(&raw_json)
    ///   2. 调用 extract_prompt_text(&raw_json_long)
    ///
    /// 预期结果：
    ///   - 正断言：短 prompt 原样返回
    ///   - 正断言：长 prompt 截断到 60 字 + "…"
    ///   - 负断言：长 prompt 不应返回完整 70 字
    #[test]
    fn test_extract_prompt_text_short_and_truncated() {
        let short =
            json!({"hook_event_name": "UserPromptSubmit", "prompt": "帮我重构 user_service.rs"});
        let long_text = "A".repeat(70);
        let long = json!({"hook_event_name": "UserPromptSubmit", "prompt": long_text});

        let result_short = extract_prompt_text(&short);
        let result_long = extract_prompt_text(&long);

        assert_eq!(
            result_short,
            Some("帮我重构 user_service.rs".to_string()),
            "短 prompt 应原样返回"
        );
        let long_result = result_long.expect("长 prompt 应返回 Some");
        assert!(
            long_result.ends_with('…'),
            "长 prompt 应以 … 结尾，实际：{long_result}"
        );
        assert!(
            long_result.chars().count() <= 61,
            "截断后长度应 ≤ 61（60字 + …），实际：{}",
            long_result.chars().count()
        );
        assert_ne!(
            long_result.chars().count(),
            70,
            "长 prompt 不应原样返回完整 70 字"
        );
    }

    /// extract_prompt_text: "message" 和 "user_message" 字段作为备选键；无任何已知键时返回 None。
    ///
    /// 数据构造：
    ///   with_message = {"message": "hello"}
    ///   with_user_message = {"user_message": "hey"}
    ///   no_keys = {}（无任何已知 prompt 键）
    ///
    /// 执行过程：
    ///   1. 调用 extract_prompt_text(&with_message) → 应返回 Some("hello")
    ///   2. 调用 extract_prompt_text(&with_user_message) → 应返回 Some("hey")
    ///   3. 调用 extract_prompt_text(&no_keys) → 应返回 None
    ///
    /// 预期结果：
    ///   - 正断言：有 "message" 时返回 Some("hello")
    ///   - 正断言：有 "user_message" 时返回 Some("hey")
    ///   - 正断言：无任何已知键时返回 None
    #[test]
    fn test_extract_prompt_text_fallback_keys_and_none() {
        let with_message = json!({"hook_event_name": "UserPromptSubmit", "message": "hello"});
        let with_user_message =
            json!({"hook_event_name": "UserPromptSubmit", "user_message": "hey"});
        let no_keys = json!({"hook_event_name": "UserPromptSubmit"});

        assert_eq!(
            extract_prompt_text(&with_message),
            Some("hello".to_string()),
            "有 message 字段时应返回其值"
        );
        assert_eq!(
            extract_prompt_text(&with_user_message),
            Some("hey".to_string()),
            "有 user_message 字段时应返回其值"
        );
        assert_eq!(
            extract_prompt_text(&no_keys),
            None,
            "无已知 prompt 键时应返回 None"
        );
    }
}
