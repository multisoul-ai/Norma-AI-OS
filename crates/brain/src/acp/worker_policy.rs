//! 推进图唯一 ACP Worker 的分级工具权限策略：多项目目录内自动放行，目录外/高危命令交用户确认。

use super::staff_path_guard::{path_allowed_for_write, path_allowed_in_roots};
use super::staff_shell::{staff_command_allowed, StaffSandboxPolicy};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// 高危破坏性 Shell 特征：即使在项目目录内，也必须经用户确认。
const DANGEROUS_SHELL_PATTERNS: [&str; 16] = [
    "rm -rf /",
    "rm -fr /",
    "rm -rf ~",
    "rm -fr ~",
    "rm -rf ..",
    "git push --force",
    "git push -f",
    "git reset --hard",
    "git clean -fd",
    "git clean -xfd",
    "drop database",
    "drop table",
    "sudo ",
    "| sh",
    "| bash",
    "/etc/",
];

const PATH_FIELDS: [&str; 10] = [
    "file_path",
    "path",
    "Path",
    "TargetFile",
    "AbsolutePath",
    "SearchPath",
    "DirectoryPath",
    "target_file",
    "file",
    "directory",
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkerPermissionPolicy {
    pub norma_bin: PathBuf,
    pub project_roots: Vec<PathBuf>,
    pub brain_state_root: Option<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkerPermissionDecision {
    AutoAllow,
    AskUser { reason: String },
}

impl WorkerPermissionPolicy {
    fn as_sandbox(&self) -> StaffSandboxPolicy {
        StaffSandboxPolicy {
            norma_bin: self.norma_bin.clone(),
            sandbox_dir: self
                .project_roots
                .first()
                .cloned()
                .unwrap_or_else(|| PathBuf::from("/")),
            project_roots: self.project_roots.clone(),
            brain_state_root: self.brain_state_root.clone(),
            allow_write: true,
        }
    }

    /// 裁决 ACP MapWorker 的单次工具权限请求：
    /// - 关联项目目录内的读写/搜、常规开发 Shell 与内部 Subagent 工具直接放行；
    /// - 越出项目目录、触碰 `~/.norma/brain` / `.git` 或命中高危命令转交用户审批。
    pub fn evaluate(
        &self,
        tool: &str,
        kind: &str,
        raw: &Value,
        locations: &Value,
        cwd: &Path,
    ) -> WorkerPermissionDecision {
        let lower_tool = tool.to_ascii_lowercase();
        let lower_kind = kind.to_ascii_lowercase();
        if is_subagent_tool(&lower_tool) {
            return WorkerPermissionDecision::AutoAllow;
        }
        let sandbox = self.as_sandbox();
        if is_shell_tool(&lower_tool) || lower_kind == "execute" {
            return self.evaluate_shell(raw, cwd, &sandbox);
        }
        if is_write_tool(&lower_tool) || lower_kind == "edit" {
            let paths = extract_paths(raw, locations);
            if paths.is_empty() {
                return WorkerPermissionDecision::AskUser {
                    reason: "未提供可校验的写入路径".into(),
                };
            }
            if paths
                .iter()
                .all(|p| path_allowed_for_write(p, cwd, &sandbox))
            {
                return WorkerPermissionDecision::AutoAllow;
            }
            return WorkerPermissionDecision::AskUser {
                reason: "写入路径超出本项目白名单目录".into(),
            };
        }
        if is_read_tool(&lower_tool) || matches!(lower_kind.as_str(), "read" | "search") {
            let paths = extract_paths(raw, locations);
            if paths.is_empty() {
                return if path_allowed_in_roots(".", cwd, &sandbox) {
                    WorkerPermissionDecision::AutoAllow
                } else {
                    WorkerPermissionDecision::AskUser {
                        reason: "当前工作目录超出项目白名单".into(),
                    }
                };
            }
            if paths
                .iter()
                .all(|p| path_allowed_in_roots(p, cwd, &sandbox))
            {
                return WorkerPermissionDecision::AutoAllow;
            }
            return WorkerPermissionDecision::AskUser {
                reason: "读取路径超出本项目白名单目录".into(),
            };
        }
        WorkerPermissionDecision::AskUser {
            reason: format!("未知高敏工具：{tool}"),
        }
    }

    fn evaluate_shell(
        &self,
        raw: &Value,
        cwd: &Path,
        sandbox: &StaffSandboxPolicy,
    ) -> WorkerPermissionDecision {
        if staff_command_allowed(raw, &self.norma_bin) {
            return WorkerPermissionDecision::AutoAllow;
        }
        if !raw["additionalPermissions"].is_null() || !raw["url"].is_null() {
            return WorkerPermissionDecision::AskUser {
                reason: "命令请求额外权限或外部 URL".into(),
            };
        }
        let cmd_dir = extract_workdir(raw).unwrap_or_else(|| cwd.to_path_buf());
        if !path_allowed_in_roots(&cmd_dir.to_string_lossy(), cwd, sandbox) {
            return WorkerPermissionDecision::AskUser {
                reason: "命令工作目录超出项目白名单".into(),
            };
        }
        let commands = extract_commands(raw);
        if commands.is_empty() {
            return WorkerPermissionDecision::AskUser {
                reason: "无法解析待执行命令内容".into(),
            };
        }
        for cmd in &commands {
            let lowered = cmd.to_ascii_lowercase();
            if let Some(pat) = DANGEROUS_SHELL_PATTERNS
                .iter()
                .find(|pat| lowered.contains(**pat))
            {
                return WorkerPermissionDecision::AskUser {
                    reason: format!("命中高危命令模式：{pat}"),
                };
            }
            if lowered.contains("~/.ssh") || lowered.contains(".norma/brain") {
                return WorkerPermissionDecision::AskUser {
                    reason: "命令涉及敏感目录".into(),
                };
            }
            if let Some(outside) = find_outside_absolute_path(cmd, &cmd_dir, sandbox) {
                return WorkerPermissionDecision::AskUser {
                    reason: format!("命令引用项目目录外路径：{outside}"),
                };
            }
        }
        WorkerPermissionDecision::AutoAllow
    }
}

fn is_subagent_tool(tool: &str) -> bool {
    matches!(
        tool,
        "agent"
            | "task"
            | "subagent"
            | "invoke_subagent"
            | "dispatch_agent"
            | "todowrite"
            | "todo_write"
            | "update_plan"
            | "plan"
    )
}

fn is_shell_tool(tool: &str) -> bool {
    matches!(
        tool,
        "bash" | "execute" | "terminal" | "powershell" | "run_command"
    )
}

fn is_read_tool(tool: &str) -> bool {
    matches!(
        tool,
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

fn is_write_tool(tool: &str) -> bool {
    matches!(
        tool,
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

fn extract_paths(raw: &Value, locations: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(obj) = raw.as_object() {
        for key in PATH_FIELDS {
            if let Some(s) = obj
                .get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                out.push(s.to_owned());
            }
        }
    }
    if let Some(arr) = locations.as_array() {
        for item in arr {
            if let Some(s) = item["path"].as_str().filter(|s| !s.is_empty()) {
                out.push(s.to_owned());
            }
        }
    }
    out
}

fn extract_workdir(raw: &Value) -> Option<PathBuf> {
    let obj = raw.as_object()?;
    for key in ["Cwd", "cwd", "workdir", "workingDirectory"] {
        if let Some(s) = obj
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            return Some(PathBuf::from(s));
        }
    }
    None
}

fn extract_commands(raw: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(obj) = raw.as_object() {
        for key in ["normaShellCommand", "command", "CommandLine"] {
            if let Some(s) = obj
                .get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                out.push(s.to_owned());
            }
        }
    }
    out
}

fn find_outside_absolute_path(
    cmd: &str,
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
) -> Option<String> {
    const SAFE_SYS_PREFIXES: [&str; 6] = [
        "/dev/null",
        "/bin/",
        "/usr/bin/",
        "/usr/local/bin/",
        "/opt/homebrew/",
        "/System/",
    ];
    for raw_token in cmd.split_whitespace() {
        let token =
            raw_token.trim_matches(|c: char| matches!(c, '\'' | '"' | ';' | ')' | '(' | ',' | '`'));
        let candidate = token
            .split_once('=')
            .map_or(token, |(_, rhs)| rhs)
            .trim_matches(|c: char| matches!(c, '\'' | '"'));
        if !candidate.starts_with('/') || candidate.len() <= 1 {
            continue;
        }
        if SAFE_SYS_PREFIXES
            .iter()
            .any(|prefix| candidate == *prefix || candidate.starts_with(prefix))
        {
            continue;
        }
        if candidate == sandbox.norma_bin.to_string_lossy() {
            continue;
        }
        if !path_allowed_in_roots(candidate, workdir, sandbox) {
            return Some(candidate.to_owned());
        }
    }
    None
}
