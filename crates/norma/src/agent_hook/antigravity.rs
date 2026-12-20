//! Antigravity CLI (`agy` 1.5.21) 的全局 hooks.json。
//!
//! 证据：随本机 CLI 安装的
//! `~/.gemini/antigravity-cli/builtin/skills/agy-customizations/docs/hooks.md`
//! 与同目录 `SKILL.md`。全局定制根是 `~/.gemini/config/`，钩子文件是该目录下的
//! `hooks.json`。顶层键是具名钩子；`SessionStart` / `PreInvocation` /
//! `PostInvocation` / `Stop` 是扁平 handler 列表，`PreToolUse` / `PostToolUse`
//! 必须包在 `matcher` 组里。只改写 `norma-agent-hook` 这一项，保留用户的其他钩子。
//!
//! stdout 契约（同文档，以及 CLI issue #1053 对空 stdout 的实测）：
//! `PreToolUse` 缺 `decision` 时 `{}` 会在 1.4.1+ 拒绝工具，空 stdout 且退出码 0
//! 才走原来的权限流。`Stop` 的 `decision` 不是 `"continue"` 时允许结束。

use super::{atomic_file, build_hook_command, AgentHookError, AgentHookTaskState, HookSource};
use crate::protocol::AgentProfile;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

pub(super) const HOOK_NAME: &str = "norma-agent-hook";

const FLAT_EVENTS: [&str; 4] = ["SessionStart", "PreInvocation", "PostInvocation", "Stop"];
const GROUPED_EVENTS: [&str; 2] = ["PreToolUse", "PostToolUse"];

pub(super) fn install_antigravity_hooks(
    path: &Path,
    command_path: &Path,
) -> Result<(), AgentHookError> {
    if antigravity_hook_unmanaged(path)? {
        return Err(AgentHookError::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!(
                "refusing to overwrite unmanaged Antigravity hook at {}",
                path.display()
            ),
        )));
    }
    let mut root = read_object(path)?;
    let command = build_hook_command(command_path, HookSource::Antigravity);
    let mut named = json!({});
    for event_name in FLAT_EVENTS {
        named[event_name] = json!([{ "type": "command", "command": command, "timeout": 5 }]);
    }
    for event_name in GROUPED_EVENTS {
        named[event_name] = json!([{
            "matcher": "*",
            "hooks": [{ "type": "command", "command": command, "timeout": 5 }]
        }]);
    }
    root[HOOK_NAME] = named;
    atomic_file::replace(path, serde_json::to_string_pretty(&root)?.as_bytes())?;
    Ok(())
}

pub(super) fn uninstall_antigravity_hooks(path: &Path) -> Result<(), AgentHookError> {
    if !path.exists() {
        return Ok(());
    }
    let mut root = read_object(path)?;
    let removed = root
        .as_object_mut()
        .and_then(|object| object.remove(HOOK_NAME))
        .is_some();
    if removed {
        atomic_file::replace(path, serde_json::to_string_pretty(&root)?.as_bytes())?;
    }
    Ok(())
}

pub(super) fn antigravity_hooks_installed_at(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(root) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    let Some(named) = root.get(HOOK_NAME) else {
        return false;
    };
    FLAT_EVENTS
        .iter()
        .chain(GROUPED_EVENTS.iter())
        .all(|event_name| event_has_command(named, event_name))
}

pub(super) fn antigravity_hook_unmanaged(path: &Path) -> Result<bool, AgentHookError> {
    if !path.exists() {
        return Ok(false);
    }
    let text = fs::read_to_string(path)?;
    let root: Value = serde_json::from_str(&text).map_err(|_| {
        AgentHookError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("Antigravity hooks.json at {} is not JSON", path.display()),
        ))
    })?;
    let Some(named) = root.get(HOOK_NAME) else {
        return Ok(false);
    };
    Ok(contains_foreign_command(named))
}

/// `PreToolUse` 不写 stdout。其余事件写不会改变默认行为的 JSON。
pub fn passive_stdout(raw_json: &Value) -> Option<String> {
    let event = raw_json
        .get("hookEventName")
        .and_then(Value::as_str)
        .or_else(|| raw_json.get("hook_event_name").and_then(Value::as_str))?;
    match event {
        "PreToolUse" => None,
        "Stop" => Some(r#"{"decision":"proceed"}"#.to_string()),
        _ => Some("{}".to_string()),
    }
}

pub(super) fn stop_is_terminal_override(event: &super::AgentHookEvent) -> bool {
    matches!(
        event
            .raw_json
            .get("terminationReason")
            .and_then(Value::as_str),
        Some("ERROR" | "USER_CANCELED")
    )
}

pub(super) fn stop_state(event: &super::AgentHookEvent) -> Option<AgentHookTaskState> {
    if event.profile != AgentProfile::Antigravity {
        return None;
    }
    match event
        .raw_json
        .get("terminationReason")
        .and_then(Value::as_str)
    {
        Some("ERROR") => Some(AgentHookTaskState::Failed {
            message: event
                .message
                .clone()
                .or_else(|| {
                    event
                        .raw_json
                        .get("terminationReason")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_else(|| "Antigravity stopped with ERROR".to_string()),
        }),
        Some("USER_CANCELED") => Some(AgentHookTaskState::Ended),
        _ if event.raw_json.get("fullyIdle").and_then(Value::as_bool) == Some(false) => {
            Some(AgentHookTaskState::Thinking)
        }
        _ => Some(AgentHookTaskState::Done),
    }
}

fn read_object(path: &Path) -> Result<Value, AgentHookError> {
    if !path.exists() {
        return Ok(json!({}));
    }
    let text = fs::read_to_string(path)?;
    let value: Value = serde_json::from_str(&text)?;
    if !value.is_object() {
        return Err(AgentHookError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "Antigravity hooks.json at {} must be a JSON object",
                path.display()
            ),
        )));
    }
    Ok(value)
}

fn event_has_command(named: &Value, event_name: &str) -> bool {
    let Some(entries) = named.get(event_name).and_then(Value::as_array) else {
        return false;
    };
    entries.iter().any(entry_has_norma_command)
}

fn contains_foreign_command(named: &Value) -> bool {
    let Some(object) = named.as_object() else {
        return true;
    };
    object.values().any(value_has_foreign_command)
}

fn value_has_foreign_command(value: &Value) -> bool {
    if let Some(command) = value.get("command").and_then(Value::as_str) {
        if !command_is_norma(Some(command)) {
            return true;
        }
    }
    value
        .as_array()
        .is_some_and(|items| items.iter().any(value_has_foreign_command))
        || value
            .as_object()
            .is_some_and(|object| object.values().any(value_has_foreign_command))
}

fn entry_has_norma_command(entry: &Value) -> bool {
    if command_is_norma(entry.get("command").and_then(Value::as_str)) {
        return true;
    }
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|handlers| {
            handlers
                .iter()
                .any(|handler| command_is_norma(handler.get("command").and_then(Value::as_str)))
        })
}

fn command_is_norma(command: Option<&str>) -> bool {
    command.is_some_and(|command| {
        command.contains("norma-hook") && command.contains("forward --source antigravity")
    })
}
