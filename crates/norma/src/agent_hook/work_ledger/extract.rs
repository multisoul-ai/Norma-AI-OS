//! 工作账本的载荷字段解析：后台任务、子代理标识、task-notification 与跨 CLI 终态判定。

use crate::agent_hook::AgentHookEvent;
use crate::protocol::AgentProfile;
use serde_json::Value;
use std::collections::HashSet;

pub(super) fn run_in_background(raw: &Value) -> bool {
    raw.get("tool_input")
        .and_then(|input| input.get("run_in_background"))
        .and_then(Value::as_bool)
        == Some(true)
        || raw
            .get("tool_response")
            .and_then(|response| string_at(response, "status"))
            .as_deref()
            == Some("async_launched")
}

pub(super) fn is_task_stop(tool_name: Option<&str>) -> bool {
    matches!(tool_name, Some("TaskStop" | "KillShell" | "KillBash"))
}

pub(super) fn task_stop_id(raw: &Value) -> Option<String> {
    raw.get("tool_input")
        .and_then(|input| string_at(input, "task_id"))
        .or_else(|| {
            raw.get("tool_response")
                .and_then(|response| string_at(response, "task_id"))
        })
}

pub(super) fn response_work_id(raw: &Value) -> Option<String> {
    let response = raw.get("tool_response")?;
    string_at(response, "backgroundTaskId").or_else(|| string_at(response, "agentId"))
}

pub(super) fn subagent_work_id(event: &AgentHookEvent) -> Option<String> {
    first_string(
        &event.raw_json,
        &[
            "agent_id",
            "agentId",
            "subagent_id",
            "subagentId",
            "thread_id",
            "threadId",
            "task_id",
            "taskId",
        ],
    )
    .or_else(|| {
        event
            .session_id
            .as_deref()
            .filter(|sid| !sid.is_empty())
            .map(|sid| format!("session:{sid}"))
    })
}

pub(super) fn background_task_ids(raw: &Value) -> Option<HashSet<String>> {
    // Grok 只发 camelCase 的 `backgroundTasks`。已结束的条目仍留在列表里，
    // 不计为开放工作，否则回合结束后卡片会一直停在运行中。
    let tasks = raw
        .get("background_tasks")
        .or_else(|| raw.get("backgroundTasks"))?
        .as_array()?;
    Some(
        tasks
            .iter()
            .filter(|task| background_task_still_open(task))
            .filter_map(|task| string_at(task, "id"))
            .collect(),
    )
}

fn background_task_still_open(task: &Value) -> bool {
    // Grok 的 monitor 是常驻监视（可跑数小时），有事件才唤醒新回合，不算本回合未结清的工作。
    string_at(task, "type").as_deref() != Some("monitor")
        && !string_at(task, "status").is_some_and(|status| {
            matches!(status.to_ascii_lowercase().as_str(), "completed" | "failed")
        })
}

pub(super) fn is_immediate_terminal_event(event: &AgentHookEvent) -> bool {
    match event.provider_event.as_str() {
        "StopFailure" | "StopCancelled" => true,
        "Interrupt" if event.profile == AgentProfile::Kimi => true,
        "Stop" if event.profile == AgentProfile::Antigravity => {
            super::super::antigravity::stop_is_terminal_override(event)
        }
        "turn/completed" if event.profile == AgentProfile::Codex => matches!(
            event.raw_json["turn"]["status"].as_str(),
            Some("failed" | "interrupted")
        ),
        _ => false,
    }
}

pub(super) fn is_completion_stop_event(event: &AgentHookEvent) -> bool {
    match event.provider_event.as_str() {
        "Stop" => true,
        "turn/completed" if event.profile == AgentProfile::Codex => {
            event.raw_json["turn"]["status"].as_str() == Some("completed")
        }
        _ => false,
    }
}

pub(super) fn provider_reports_not_idle(event: &AgentHookEvent) -> Option<bool> {
    if event.profile == AgentProfile::Antigravity {
        return event
            .raw_json
            .get("fullyIdle")
            .and_then(Value::as_bool)
            .map(|idle| !idle);
    }
    None
}

pub(super) fn prompt_text(raw: &Value) -> Option<String> {
    first_string(raw, &["prompt", "message", "user_message"])
}

/// 整段 prompt 只由已结清的 `<task-notification>` 组成时，它是 Claude 的自动回合。
/// running 或不完整的通知块会让整段返回 false。
pub fn prompt_is_only_settled_task_notification(prompt: &str) -> bool {
    let mut rest = prompt.to_string();
    let mut saw_settled = false;
    while let Some(start) = rest.find("<task-notification>") {
        let Some(relative_end) = rest[start..].find("</task-notification>") else {
            return false;
        };
        let end = start + relative_end + "</task-notification>".len();
        if settled_notification_ids(&rest[start..end]).is_empty() {
            return false;
        }
        saw_settled = true;
        rest.replace_range(start..end, "");
    }
    saw_settled && rest.trim().is_empty()
}

pub(super) fn settled_notification_ids(prompt: &str) -> Vec<String> {
    let mut ids = Vec::new();
    for block in prompt.split("<task-notification>").skip(1) {
        let Some(status) = tag_text(block, "status") else {
            continue;
        };
        if status.is_empty() || status.eq_ignore_ascii_case("running") {
            continue;
        }
        if let Some(id) = tag_text(block, "task-id") {
            ids.push(id);
        }
        if let Some(id) = tag_text(block, "tool-use-id") {
            ids.push(id);
        }
    }
    ids
}

fn tag_text(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = block.find(&open)? + open.len();
    let rest = block.get(start..)?;
    let end = rest.find(&close)?;
    Some(rest[..end].trim().to_string())
}

pub(super) fn first_string(raw: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| string_at(raw, key))
}

pub(super) fn string_at(raw: &Value, key: &str) -> Option<String> {
    raw.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}
