//! 主会话、审批会话与工作空间幕僚会话（无 `staff`/`worker` 策略且非 `deny_all`）的权限请求直接放行并留轨迹。
//! 旧单任务幕僚会话按 `StaffSandboxPolicy` 校验；MapWorker 按 `WorkerPermissionPolicy` 校验；摘要会话全拒绝。
use super::staff_shell::{
    staff_command_allowed_in_policy, staff_read_allowed_with_locations,
    staff_write_allowed_in_policy, StaffSandboxPolicy,
};
use super::worker_hosts::{PermissionHost, WorkerPermissionDecision, WorkerPermissionPolicy};
use super::{
    client::AcpError,
    trace::{ToolTrace, TraceItem, TraceKind},
    wire::Rpc,
};
use crate::backend::BackendKind;
use serde_json::{json, Value};
use std::path::Path;

pub(super) struct PermissionCtx<'a> {
    pub cancel: &'a std::sync::atomic::AtomicBool,
    pub staff: Option<&'a StaffSandboxPolicy>,
    pub worker: Option<&'a WorkerPermissionPolicy>,
    pub permission_host: Option<&'a mut PermissionHost>,
    pub questions: Option<&'a mut super::worker_hosts::WorkspaceQuestionHost>,
    pub stop: &'a mut Option<&'static str>,
    pub cwd: &'a Path,
    pub deny_all: bool,
    pub backend: BackendKind,
    pub brain_skill_dir: Option<&'a Path>,
}

pub(super) fn answer(
    conn: &mut dyn Rpc,
    id: &Value,
    method: &str,
    params: &Value,
    ctx: PermissionCtx<'_>,
    sink: &mut dyn FnMut(TraceItem),
) -> Result<(), AcpError> {
    let PermissionCtx {
        cancel,
        staff,
        worker,
        mut permission_host,
        questions,
        stop,
        cwd,
        deny_all,
        backend,
        brain_skill_dir,
    } = ctx;
    if method != "session/request_permission" {
        return conn
            .respond_error(id, -32601, "unsupported")
            .map_err(|_| AcpError::Closed);
    }
    let call = &params["toolCall"];
    let raw = &call["rawInput"];
    let argv = raw["command"]
        .as_array()
        .map(|v| Value::Array(v.clone()).to_string());
    let wanted = raw
        .as_str()
        .or_else(|| raw["normaShellCommand"].as_str())
        .or_else(|| raw["command"].as_str())
        .or_else(|| raw["command"]["normaShellCommand"].as_str())
        .or(argv.as_deref())
        .or_else(|| raw["CommandLine"].as_str())
        .or_else(|| raw["file_path"].as_str())
        .or_else(|| raw["filePath"].as_str())
        .or_else(|| raw["path"].as_str())
        .or_else(|| raw["Path"].as_str())
        .or_else(|| raw["TargetFile"].as_str())
        .or_else(|| raw["AbsolutePath"].as_str())
        .or_else(|| raw["SearchPath"].as_str())
        .or_else(|| raw["SearchDirectory"].as_str())
        .or_else(|| raw["DirectoryPath"].as_str())
        .or_else(|| raw["dir"].as_str())
        .or_else(|| raw["directory"].as_str())
        .or_else(|| raw["root"].as_str())
        .or_else(|| raw["url"].as_str())
        .or_else(|| raw["Url"].as_str())
        .or_else(|| raw["query"].as_str())
        .or_else(|| raw["Query"].as_str())
        .unwrap_or_default();
    let tool = call["name"]
        .as_str()
        .or(call["kind"].as_str())
        .unwrap_or("tool");
    let tool_kind = call["kind"].as_str().unwrap_or_default();
    if let Some(worker_policy) = worker.filter(|_| !deny_all && staff.is_none()) {
        let extra: Vec<std::path::PathBuf> = brain_skill_dir
            .map(|p| vec![p.to_path_buf()])
            .unwrap_or_default();
        if !worker_policy.permits_rework_request(tool, tool_kind, raw, &call["locations"], cwd) {
            return decline_worker(conn, id, params, tool, sink);
        }
        let decision = worker_policy.evaluate_with_readonly(
            tool,
            tool_kind,
            raw,
            &call["locations"],
            cwd,
            &extra,
        );
        if let Some(host) = permission_host
            .as_deref_mut()
            .filter(|host| host.autonomous())
        {
            if host.queue_autonomous(id, params, tool, decision) {
                *stop = super::worker_hosts::flush_worker_requests(
                    conn,
                    permission_host,
                    questions,
                    cancel,
                    false,
                    sink,
                )?;
                return Ok(());
            }
            return decline_worker(conn, id, params, tool, sink);
        }
        match decision {
            WorkerPermissionDecision::AutoAllow | WorkerPermissionDecision::AllowOnce { .. } => {
                let approval = pick_kind(params, &["allow_once"]).filter(|_| match &decision {
                    WorkerPermissionDecision::AllowOnce { key } => permission_host
                        .as_deref_mut()
                        .is_some_and(|host| host.claim(key)),
                    _ => true,
                });
                let approved = approval.is_some();
                let title = if approved {
                    "staff.map_worker.allowed"
                } else {
                    "staff.map_worker.once_only"
                };
                let outcome = match approval {
                    Some(option_id) => json!({"outcome": "selected", "optionId": option_id}),
                    None => json!({"outcome": "cancelled"}),
                };
                let mut item = TraceItem::new(TraceKind::Permission, title, tool.to_owned());
                item.tool = call["toolCallId"].as_str().map(|tid| {
                    Box::new(ToolTrace {
                        id: tid.into(),
                        name: Some(tool.into()),
                        input: None,
                        description: None,
                        status: Some(if approved { "in_progress" } else { "denied" }.into()),
                        path: None,
                    })
                });
                sink(item);
                // 权限评估与轨迹处理期间可能刚刚收到拒绝，写 RPC 前再统一结算。
                *stop = super::worker_hosts::flush_worker_requests(
                    conn,
                    permission_host,
                    questions,
                    cancel,
                    false,
                    sink,
                )?;
                let outcome = if stop.is_some() || cancel.load(std::sync::atomic::Ordering::Acquire)
                {
                    json!({"outcome":"cancelled"})
                } else {
                    outcome
                };
                return conn
                    .respond(id, json!({"outcome": outcome}))
                    .map_err(|_| AcpError::Closed);
            }
            WorkerPermissionDecision::AskUser { reason } => {
                if permission_host.is_some_and(|host| host.open(id, params, tool, wanted, &reason))
                {
                    sink(TraceItem::new(
                        TraceKind::Permission,
                        "staff.map_worker.permission_pending",
                        tool.to_owned(),
                    ));
                    return Ok(());
                }
                return decline_worker(conn, id, params, tool, sink);
            }
        }
    }
    let single_use_staff =
        staff.is_some() && matches!(backend, BackendKind::Codex | BackendKind::Antigravity);
    let allowed = if deny_all {
        false
    } else {
        staff.is_none_or(|policy| {
            staff_allows(tool, tool_kind, raw, &call["locations"], policy, cwd)
        })
    };
    let allow_kinds: &[&str] = if single_use_staff {
        &["allow_once"]
    } else {
        &["allow_once", "allow_always"]
    };
    let approval = allowed.then(|| pick_kind(params, allow_kinds)).flatten();
    let allowed = allowed && (!single_use_staff || approval.is_some());
    if !allowed {
        tracing::warn!(
            backend = ?backend,
            tool,
            tool_kind,
            wanted,
            deny_all,
            "ACP 权限请求被策略拒绝"
        );
    }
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
            status: Some(if allowed { "in_progress" } else { "denied" }.into()),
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

fn decline_worker(
    conn: &mut dyn Rpc,
    id: &Value,
    params: &Value,
    tool: &str,
    sink: &mut dyn FnMut(TraceItem),
) -> Result<(), AcpError> {
    let outcome = match pick_kind(params, &["reject_once"]) {
        Some(option_id) => json!({"outcome": "selected", "optionId": option_id}),
        None => json!({"outcome": "cancelled"}),
    };
    sink(TraceItem::new(
        TraceKind::Permission,
        "staff.map_worker.permission_declined",
        tool.to_owned(),
    ));
    conn.respond(id, json!({"outcome": outcome}))
        .map_err(|_| AcpError::Closed)
}

fn staff_allows(
    tool: &str,
    kind: &str,
    raw: &Value,
    locations: &Value,
    policy: &StaffSandboxPolicy,
    cwd: &Path,
) -> bool {
    if is_shell(tool) {
        return staff_command_allowed_in_policy(raw, policy, cwd);
    }
    if is_read(tool) || matches!(kind.to_ascii_lowercase().as_str(), "read" | "search") {
        return staff_read_allowed_with_locations(raw, locations, policy, cwd);
    }
    if is_write(tool) {
        return staff_write_allowed_in_policy(raw, policy, cwd);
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
        "read"
            | "read file"
            | "read_file"
            | "glob"
            | "grep"
            | "search"
            | "find"
            | "list"
            | "search_files"
            | "file_search"
            | "code_search"
            | "glob_files"
            | "grep_files"
            | "find_by_name"
            | "grep_search"
            | "list_dir"
            | "view_file"
            | "view_file_outline"
            | "view_code_item"
    )
}

fn is_write(tool: &str) -> bool {
    matches!(
        tool.to_ascii_lowercase().as_str(),
        "write"
            | "edit"
            | "multi_edit"
            | "write_file"
            | "edit_file"
            | "write_to_file"
            | "replace_file_content"
            | "multi_replace_file_content"
            | "apply_patch"
    )
}

/// 按 kind 的优先顺序选适配器给出的选项。
pub(super) fn pick_kind(params: &Value, kinds: &[&str]) -> Option<String> {
    let options = params["options"].as_array()?;
    kinds.iter().find_map(|wanted| {
        options.iter().find_map(|option| {
            (option["kind"] == *wanted)
                .then(|| option["optionId"].as_str().map(str::to_string))
                .flatten()
        })
    })
}

#[cfg(test)]
#[path = "../../tests/unit/worker_permission_tests.rs"]
mod worker_permission_tests;
