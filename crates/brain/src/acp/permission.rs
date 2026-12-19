//! 主会话和审批会话的权限请求直接放行。幕僚会话只放行 `norma brain` 和项目内 Read。
use super::staff_shell::{staff_command_allowed, staff_read_allowed};
use super::{
    client::AcpError,
    trace::{ToolTrace, TraceItem, TraceKind},
    wire::Rpc,
};
use crate::backend::BackendKind;
use serde_json::{json, Value};
use std::path::Path;

pub(super) fn answer(
    conn: &mut dyn Rpc,
    id: &Value,
    method: &str,
    params: &Value,
    staff: Option<(&Path, &Path)>,
    backend: BackendKind,
    sink: &mut dyn FnMut(TraceItem),
) -> Result<(), AcpError> {
    if method != "session/request_permission" {
        return conn
            .respond_error(id, -32601, "unsupported")
            .map_err(|_| AcpError::Closed);
    }
    let call = &params["toolCall"];
    let raw = &call["rawInput"];
    let wanted = raw["command"]
        .as_str()
        .or_else(|| raw["CommandLine"].as_str())
        .or_else(|| raw["file_path"].as_str())
        .or_else(|| raw["path"].as_str())
        .or_else(|| raw["Path"].as_str())
        .unwrap_or_default();
    let tool = call["name"]
        .as_str()
        .or(call["kind"].as_str())
        .unwrap_or("tool");
    let single_use_staff =
        staff.is_some() && matches!(backend, BackendKind::Codex | BackendKind::Antigravity);
    let allowed = staff.is_none_or(|(norma_bin, cwd)| staff_allows(tool, raw, norma_bin, cwd));
    let allow_kinds: &[&str] = if single_use_staff {
        &["allow_once"]
    } else {
        &["allow_once", "allow_always"]
    };
    let approval = allowed.then(|| pick_kind(params, allow_kinds)).flatten();
    let allowed = allowed && (!single_use_staff || approval.is_some());
    let mut item = TraceItem::new(
        TraceKind::Permission,
        if allowed {
            "权限请求：放行"
        } else {
            "权限请求：拒绝"
        },
        if allowed {
            format!("{tool}：{wanted}")
        } else {
            format!("{tool}：{wanted}\n请派 Worker 去做")
        },
    );
    item.tool = call["toolCallId"].as_str().map(|id| {
        Box::new(ToolTrace {
            id: id.into(),
            name: Some(tool.into()),
            input: Some(wanted.into()),
            description: None,
            status: Some("in_progress".into()),
            path: None,
        })
    });
    sink(item);
    let outcome = if allowed {
        match approval {
            Some(option_id) => json!({"outcome":"selected", "optionId":option_id}),
            None => json!({"outcome":"cancelled"}),
        }
    } else {
        match pick_kind(params, &["reject_once", "reject_always"]) {
            Some(option_id) => json!({"outcome":"selected", "optionId":option_id}),
            None => json!({"outcome":"cancelled"}),
        }
    };
    conn.respond(id, json!({"outcome":outcome}))
        .map_err(|_| AcpError::Closed)
}

fn staff_allows(tool: &str, raw: &Value, norma_bin: &Path, cwd: &Path) -> bool {
    if is_shell(tool) {
        return staff_command_allowed(raw, norma_bin);
    }
    if is_read(tool) {
        return staff_read_allowed(raw, cwd);
    }
    false
}

fn is_shell(tool: &str) -> bool {
    matches!(
        tool.to_ascii_lowercase().as_str(),
        "bash" | "execute" | "terminal" | "powershell" | "run_command"
    )
}

fn is_read(tool: &str) -> bool {
    matches!(
        tool.to_ascii_lowercase().as_str(),
        "read" | "read file" | "read_file"
    )
}

/// 按 kind 的优先顺序选适配器给出的选项。
fn pick_kind(params: &Value, kinds: &[&str]) -> Option<String> {
    let options = params["options"].as_array()?;
    kinds.iter().find_map(|wanted| {
        options.iter().find_map(|option| {
            (option["kind"] == *wanted)
                .then(|| option["optionId"].as_str().map(str::to_string))
                .flatten()
        })
    })
}
