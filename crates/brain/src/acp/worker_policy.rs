//! 推进图唯一 ACP Worker 的分级工具权限策略：多项目目录内自动放行，目录外/高危命令交用户确认。

pub(crate) mod rework;
use super::staff_path_guard::{path_allowed_for_write, path_allowed_in_roots};
use super::staff_shell::StaffSandboxPolicy;
use super::worker_scope::{External, WorkerScope};
use super::worker_shell::{evaluate_shell_script, expand_tilde};
use serde_json::Value;
use std::path::{Path, PathBuf};

const PATH_FIELDS: [&str; 18] = [
    "file_path",
    "path",
    "Path",
    "filePath",
    "notebook_path",
    "TargetFile",
    "AbsolutePath",
    "SearchPath",
    "DirectoryPath",
    "SearchDirectory",
    "target_file",
    "file",
    "dir",
    "directory",
    "root",
    "folder",
    "target_directory",
    "workspace",
];

const COMMAND_KEYS: [&str; 3] = ["normaShellCommand", "command", "CommandLine"];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkerPermissionPolicy {
    pub scope: WorkerScope,
    pub norma_bin: PathBuf,
    pub project_roots: Vec<PathBuf>,
    pub brain_state_root: Option<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkerPermissionDecision {
    AutoAllow,
    AllowOnce { key: String },
    AskUser { reason: String },
}

impl WorkerPermissionPolicy {
    fn as_sandbox(&self, extra_readonly_roots: &[PathBuf]) -> StaffSandboxPolicy {
        StaffSandboxPolicy {
            norma_bin: self.norma_bin.clone(),
            sandbox_dir: self
                .project_roots
                .first()
                .cloned()
                .unwrap_or_else(|| PathBuf::from("/")),
            project_roots: self.project_roots.clone(),
            extra_readonly_roots: extra_readonly_roots.to_vec(),
            brain_state_root: self.brain_state_root.clone(),
            allow_write: !self.scope.read_only,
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
        self.evaluate_with_readonly(tool, kind, raw, locations, cwd, &[])
    }

    /// 带额外只读白名单（如托管 `norma-brain` 技能叶子目录）裁决 ACP MapWorker 工具权限。
    pub fn evaluate_with_readonly(
        &self,
        tool: &str,
        kind: &str,
        raw: &Value,
        locations: &Value,
        cwd: &Path,
        extra_readonly_roots: &[PathBuf],
    ) -> WorkerPermissionDecision {
        let lower_tool = tool.to_ascii_lowercase();
        let lower_kind = kind.to_ascii_lowercase();
        if !raw["additionalPermissions"].is_null()
            || !raw["url"].is_null()
            || !raw["env"].is_null()
            || !raw["command"]["env"].is_null()
            || !raw["command"]["additionalPermissions"].is_null()
        {
            return WorkerPermissionDecision::AskUser {
                reason: "请求附带额外权限或环境覆盖".into(),
            };
        }
        if is_subagent_tool(&lower_tool)
            && !has_command_smuggling(raw)
            && !matches!(lower_kind.as_str(), "execute" | "edit" | "delete")
        {
            return WorkerPermissionDecision::AutoAllow;
        }
        let sandbox = self.as_sandbox(extra_readonly_roots);
        if is_shell_tool(&lower_tool) || lower_kind == "execute" {
            return self.evaluate_shell(raw, cwd, &sandbox);
        }
        if has_command_smuggling(raw) {
            return WorkerPermissionDecision::AskUser {
                reason: "读写工具请求夹带命令字段".into(),
            };
        }
        let Some(request_dir) =
            extract_workdir(raw, cwd).filter(|dir| path_allowed_in_roots(".", dir, &sandbox))
        else {
            return WorkerPermissionDecision::AskUser {
                reason: "工作目录超出项目白名单".into(),
            };
        };
        let cwd = &request_dir;
        if lower_kind == "delete"
            || (self.scope.read_only && (is_write_tool(&lower_tool) || lower_kind == "edit"))
        {
            return WorkerPermissionDecision::AskUser {
                reason: "超出当前任务的写入范围".into(),
            };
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
                .all(|p| check_tool_path(p, cwd, &sandbox, true))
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
                .all(|p| check_tool_path(p, cwd, &sandbox, false))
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
        let Some(cmd_dir) = extract_workdir(raw, cwd) else {
            return WorkerPermissionDecision::AskUser {
                reason: "工作目录不明确".into(),
            };
        };
        if !path_allowed_in_roots(&cmd_dir.to_string_lossy(), cwd, sandbox) {
            return WorkerPermissionDecision::AskUser {
                reason: "命令工作目录超出项目白名单".into(),
            };
        }
        let Ok(commands) = extract_commands(raw) else {
            return WorkerPermissionDecision::AskUser {
                reason: "无法解析待执行命令内容".into(),
            };
        };
        if commands.is_empty() || commands.windows(2).any(|w| w[0] != w[1]) {
            return WorkerPermissionDecision::AskUser {
                reason: "无法解析待执行命令内容".into(),
            };
        }
        if let Some(effect) = self
            .scope
            .external(&commands[0], &cmd_dir, &self.project_roots)
        {
            if !matches!(&effect, External::Once(key) if key.starts_with("delete:") && !path_allowed_for_write(&key[7..], &cmd_dir, sandbox))
            {
                return match effect {
                    External::Once(key) => WorkerPermissionDecision::AllowOnce { key },
                    _ => WorkerPermissionDecision::AutoAllow,
                };
            }
        }
        for cmd in &commands {
            if let Err(reason) = evaluate_shell_script(cmd, &cmd_dir, sandbox) {
                return WorkerPermissionDecision::AskUser { reason };
            }
        }
        WorkerPermissionDecision::AutoAllow
    }
}

fn check_tool_path(raw: &str, cwd: &Path, sandbox: &StaffSandboxPolicy, for_write: bool) -> bool {
    let candidate = if raw.starts_with('~') {
        let Some(expanded) = expand_tilde(raw) else {
            return false;
        };
        expanded
    } else {
        raw.to_owned()
    };
    if for_write {
        path_allowed_for_write(&candidate, cwd, sandbox)
    } else {
        path_allowed_in_roots(&candidate, cwd, sandbox)
    }
}

fn has_command_smuggling(raw: &Value) -> bool {
    let Some(obj) = raw.as_object() else {
        return false;
    };
    COMMAND_KEYS
        .iter()
        .any(|key| obj.get(*key).is_some_and(|v| !v.is_null()))
}

fn is_subagent_tool(tool: &str) -> bool {
    matches!(
        tool,
        "agent"
            | "task"
            | "subagent"
            | "invoke_subagent"
            | "dispatch_agent"
            | "define_subagent"
            | "manage_subagents"
            | "todowrite"
            | "todo_write"
            | "update_plan"
            | "update_steps"
            | "exit_plan_mode"
            | "enter_plan_mode"
            | "taskcreate"
            | "taskupdate"
            | "tasklist"
            | "taskget"
            | "taskoutput"
            | "taskstop"
            | "skill"
            | "plan"
    )
}

fn is_shell_tool(tool: &str) -> bool {
    matches!(
        tool,
        "bash"
            | "execute"
            | "exec_command"
            | "shell"
            | "shell_command"
            | "terminal"
            | "powershell"
            | "run_command"
    )
}

fn is_read_tool(tool: &str) -> bool {
    matches!(
        tool,
        "read"
            | "read file"
            | "read_file"
            | "read_many_files"
            | "glob"
            | "grep"
            | "ripgrep"
            | "rg"
            | "search"
            | "find"
            | "find_files"
            | "list"
            | "ls"
            | "list_directory"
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
            | "notebookedit"
            | "notebook_edit"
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
        for arr_key in ["paths", "files"] {
            if let Some(arr) = obj.get(arr_key).and_then(Value::as_array) {
                for item in arr {
                    out.push(
                        item.as_str()
                            .or_else(|| item["path"].as_str())
                            .unwrap_or_default()
                            .to_owned(),
                    );
                }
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

fn extract_workdir(raw: &Value, cwd: &Path) -> Option<PathBuf> {
    let mut dir = None;
    for obj in [raw, &raw["command"]] {
        for key in [
            "Cwd",
            "cwd",
            "workdir",
            "workingDirectory",
            "working_directory",
            "workingDir",
        ] {
            if obj[key].is_null() {
                continue;
            }
            let candidate = cwd.join(obj[key].as_str()?);
            if dir.as_ref().is_some_and(|prev| prev != &candidate) {
                return None;
            }
            dir = Some(candidate);
        }
    }
    Some(dir.unwrap_or_else(|| cwd.to_path_buf()))
}

/// 仅排除可确认无副作用的读取，未知脚本按潜在写入保守处理。
pub(super) fn needs_reservation(call: &Value) -> bool {
    let Ok(commands) = extract_commands(&call["rawInput"]) else {
        return true;
    };
    match commands.as_slice() {
        [] => !matches!(call["kind"].as_str(), Some("read" | "search")),
        [command] => !plain_arguments(command, 0).is_some_and(|args| {
            matches!(
                args[0].as_str(),
                "cat" | "ls" | "pwd" | "head" | "tail" | "wc" | "grep" | "rg"
            ) && !args
                .iter()
                .any(|a| a.starts_with("--pre") || a.starts_with("--output"))
        }),
        _ => true,
    }
}

/// 同一命令的外层 shell 和引号不是新授权。只用于抑制重复询问，不用于放行。
pub(super) fn denied_request_key(raw: &Value, locations: &Value) -> String {
    let base = Path::new(".");
    if let (Ok(commands), Some(dir)) = (extract_commands(raw), extract_workdir(raw, base)) {
        if let [command] = commands.as_slice() {
            if let Some(argv) = plain_arguments(command, 0) {
                return serde_json::json!([dir, argv]).to_string();
            }
        }
    }
    serde_json::json!([raw, locations]).to_string()
}

fn plain_arguments(command: &str, depth: usize) -> Option<Vec<String>> {
    if depth > 2 || command.len() > 65536 || command.contains(['\0', '\r']) {
        return None;
    }
    let parts = super::worker_shell_lex::parse_shell(command).ok()?;
    let [part] = parts.as_slice() else {
        return None;
    };
    if !part.env_assignments.is_empty()
        || !part.redirects.is_empty()
        || !part.heredocs.is_empty()
        || part.argv.is_empty()
    {
        return None;
    }
    let args = part
        .argv
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>();
    if let ["sh" | "bash" | "zsh" | "/bin/sh" | "/bin/bash" | "/bin/zsh", "-c" | "-lc", script] =
        args.as_slice()
    {
        return plain_arguments(script, depth + 1);
    }
    Some(args.into_iter().map(str::to_owned).collect())
}

fn extract_commands(raw: &Value) -> Result<Vec<String>, ()> {
    if let Some(s) = raw.as_str() {
        return Ok(if s.trim().is_empty() {
            Vec::new()
        } else {
            vec![s.to_owned()]
        });
    }
    let obj = raw.as_object().ok_or(())?;
    let mut out = Vec::new();
    for key in COMMAND_KEYS {
        let Some(val) = obj.get(key) else { continue };
        if val.is_null() {
            continue;
        }
        if key == "command" {
            if let Some(s) = val.as_str() {
                if !s.trim().is_empty() {
                    out.push(s.to_owned());
                }
            } else if let Some(inner) = val.get("normaShellCommand").and_then(Value::as_str) {
                if !inner.trim().is_empty() {
                    out.push(inner.to_owned());
                }
            } else if let Some(arr) = val.as_array() {
                let mut parts = Vec::new();
                for item in arr {
                    parts.push(item.as_str().ok_or(())?.to_owned());
                }
                if !parts.is_empty() {
                    out.push(super::worker_shell::shell_join(&parts));
                }
            } else {
                return Err(());
            }
        } else {
            let s = val.as_str().ok_or(())?;
            if !s.trim().is_empty() {
                out.push(s.to_owned());
            }
        }
    }
    Ok(out)
}
