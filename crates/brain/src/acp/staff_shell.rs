//! 幕僚会话的工具门禁。主会话和审批会话不走这里。
//!
//! D20/D32 权限边界：
//! - Shell：放行 `norma_bin brain ...` 及当前工作空间项目根内的单条非串联只读检索命令；
//! - 文件读/搜/写/改：放行当前工作空间 `project_roots` 内路径，以及 `sandbox_dir/.tmp-*.json` 瞬时载荷写入；
//! - 严禁经符号链接、`..` 或直接路径越界访问 `brain_state_root`（`~/.norma/brain/**`）或工作空间外目录。

use super::client_types::SessionOptions;
pub use super::staff_path_guard::is_sandbox_tmp_json;
use super::staff_path_guard::{inside_single_dir, path_allowed_for_write, path_allowed_in_roots};
#[cfg(test)]
use super::staff_path_guard::{lexical, resolve_real_path};
use super::staff_readonly_cmd::readonly_command_allowed;
use crate::backend::BackendKind;
use serde_json::Value;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// 工作空间常驻幕僚沙盒策略：决定允许调用的 `norma` 路径、沙盒目录与当前工作空间全部项目根。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StaffSandboxPolicy {
    pub norma_bin: PathBuf,
    pub sandbox_dir: PathBuf,
    pub project_roots: Vec<PathBuf>,
    /// 本轮显式调用单个技能时临时授予的只读目录（严禁写入与访问 `brain_state_root`）。
    pub extra_readonly_roots: Vec<PathBuf>,
    /// `~/.norma/brain` 根目录：除 `sandbox_dir/.tmp-*.json` 外，一律禁止读写。
    pub brain_state_root: Option<PathBuf>,
    /// 是否开放 D20 工作空间项目内读写与 `sandbox/.tmp-*.json` 写入；旧单任务默认关闭。
    pub allow_write: bool,
}

impl StaffSandboxPolicy {
    /// 兼容旧单项目调用方：把单个项目根目录同时作为 `cwd` 与唯一允许只读目录。
    pub fn single_project(norma_bin: PathBuf, project_root: PathBuf) -> Self {
        Self {
            norma_bin,
            sandbox_dir: project_root.clone(),
            project_roots: vec![project_root],
            extra_readonly_roots: Vec::new(),
            brain_state_root: None,
            allow_write: false,
        }
    }

    /// 注入当前后端托管的 `norma-brain` 技能叶子目录（只读且去重，受 `brain_state_root` 约束）。
    pub fn push_managed_brain_skill(&mut self, kind: BackendKind, env: &[(String, String)]) {
        if let Some(dir) = managed_brain_skill_dir(kind, env) {
            if !self.extra_readonly_roots.contains(&dir) {
                self.extra_readonly_roots.push(dir);
            }
        }
    }

    /// 按会话配置构造幕僚沙盒策略，并附带当前后端托管的 `norma-brain` 只读技能目录。
    pub(crate) fn for_session(options: &SessionOptions) -> Option<Self> {
        let mut policy = options.staff_sandbox.clone().or_else(|| {
            options
                .staff_shell
                .clone()
                .map(|bin| Self::single_project(bin, options.cwd.clone()))
        })?;
        policy.push_managed_brain_skill(options.kind, &options.env);
        Some(policy)
    }
}

/// 解析当前后端托管的 `norma-brain` 技能叶子目录（不放开父级 `skills/`）。
pub fn managed_brain_skill_dir(kind: BackendKind, env: &[(String, String)]) -> Option<PathBuf> {
    use norma::orchestration::{CliHomeOverrides, InstallPaths, OrchestrationProvider};

    let home = match env.iter().rev().find(|(key, _)| key == "HOME") {
        Some((_, value)) => OsString::from(value),
        None => std::env::var_os("HOME")?,
    };
    let home = PathBuf::from(home);
    if home.as_os_str().is_empty() || !home.is_absolute() {
        return None;
    }
    let provider = match kind {
        BackendKind::ClaudeCode => OrchestrationProvider::Claude,
        BackendKind::Codex => OrchestrationProvider::Codex,
        BackendKind::OpenCode => OrchestrationProvider::OpenCode,
        BackendKind::Antigravity => OrchestrationProvider::Antigravity,
    };
    InstallPaths::for_home_bundle_bin_and_env(&home, Path::new("/"), &CliHomeOverrides::default())
        .brain_skill_path(provider)
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

/// 拆开 `rawInput` 后，所有存在的命令字段都必须是合法的 `norma_bin brain ...`，
/// 防止携带多个命令字段（如同时传 `command` 与 `CommandLine`）走私越权命令。
pub fn staff_command_allowed(raw_input: &Value, norma_bin: &Path) -> bool {
    if !raw_input["additionalPermissions"].is_null() || !raw_input["url"].is_null() {
        return false;
    }
    let Some(commands) = all_commands(raw_input) else {
        return false;
    };
    !commands.is_empty()
        && commands
            .iter()
            .all(|command| command_allowed(command, norma_bin))
}

/// 工作空间策略版命令门禁：允许 `norma_bin brain ...` 与 D32 项目内非串联只读检索命令。
pub fn staff_command_allowed_in_policy(
    raw_input: &Value,
    policy: &StaffSandboxPolicy,
    default_workdir: &Path,
) -> bool {
    if !raw_input["additionalPermissions"].is_null() || !raw_input["url"].is_null() {
        return false;
    }
    let Some(workdir) = resolve_command_workdir(raw_input, default_workdir, policy) else {
        return false;
    };
    let Some(commands) = all_commands(raw_input) else {
        return false;
    };
    !commands.is_empty()
        && commands.iter().all(|command| {
            command_allowed(command, &policy.norma_bin)
                || readonly_shell_allowed(command, &workdir, policy)
        })
}

fn readonly_shell_allowed(command: &str, workdir: &Path, policy: &StaffSandboxPolicy) -> bool {
    if command.contains('\0') {
        return false;
    }
    let Some(body) = peel_shell(command) else {
        return false;
    };
    let Some(argv) = split_argv(&body) else {
        return false;
    };
    readonly_command_allowed(&argv, workdir, policy)
}

fn resolve_command_workdir(
    raw_input: &Value,
    default_workdir: &Path,
    policy: &StaffSandboxPolicy,
) -> Option<PathBuf> {
    let mut workdir = default_workdir.to_path_buf();
    if let Some(object) = raw_input.as_object() {
        for key in ["Cwd", "cwd", "workdir", "workingDirectory"] {
            let Some(value) = object.get(key) else {
                continue;
            };
            if value.is_null() {
                continue;
            }
            let dir = value.as_str()?;
            if !path_allowed_in_roots(dir, default_workdir, policy)
                && !inside_single_dir(dir, default_workdir, &policy.sandbox_dir)
            {
                return None;
            }
            let p = Path::new(dir);
            workdir = if p.is_absolute() {
                p.to_path_buf()
            } else {
                default_workdir.join(p)
            };
        }
    }
    Some(workdir)
}

/// 检查 `rawInput` 中所有存在的读路径字段，全部必须落在项目目录内。
#[cfg(test)]
pub(super) fn staff_read_allowed(raw_input: &Value, cwd: &Path) -> bool {
    let policy = StaffSandboxPolicy::single_project(PathBuf::new(), cwd.to_path_buf());
    staff_read_allowed_in_policy(raw_input, &policy, cwd)
}

fn has_command_smuggling(object: &serde_json::Map<String, Value>) -> bool {
    ["command", "normaShellCommand", "CommandLine"]
        .iter()
        .any(|key| object.get(*key).is_some_and(|v| !v.is_null()))
}

/// 跨 4 后端检查全部读/搜路径字段，全部须落在当前工作空间 `project_roots` 内且不在 `brain_state_root` 中。
pub fn staff_read_allowed_in_policy(
    raw_input: &Value,
    policy: &StaffSandboxPolicy,
    default_workdir: &Path,
) -> bool {
    staff_read_allowed_with_locations(raw_input, &Value::Null, policy, default_workdir)
}

/// 在 `staff_read_allowed_in_policy` 基础上额外校验 ACP `toolCall.locations` 与搜索目录别名字段。
pub fn staff_read_allowed_with_locations(
    raw_input: &Value,
    locations: &Value,
    policy: &StaffSandboxPolicy,
    default_workdir: &Path,
) -> bool {
    let mut found = false;
    if let Some(object) = raw_input.as_object() {
        if has_command_smuggling(object) {
            return false;
        }
        for key in [
            "file_path",
            "path",
            "Path",
            "filePath",
            "notebook_path",
            "SearchPath",
            "DirectoryPath",
            "SearchDirectory",
            "AbsolutePath",
            "TargetFile",
            "dir",
            "directory",
            "root",
            "cwd",
            "workdir",
            "workingDirectory",
            "folder",
            "target_directory",
            "workspace",
        ] {
            let Some(value) = object.get(key) else {
                continue;
            };
            if value.is_null() {
                continue;
            }
            let Some(path) = value.as_str() else {
                return false;
            };
            if !path_allowed_in_roots(path, default_workdir, policy) {
                return false;
            }
            found = true;
        }
        for arr_key in ["paths", "files"] {
            let Some(arr) = object.get(arr_key).and_then(Value::as_array) else {
                continue;
            };
            for item in arr {
                let Some(path) = item.as_str() else {
                    return false;
                };
                if !path_allowed_in_roots(path, default_workdir, policy) {
                    return false;
                }
                found = true;
            }
        }
    } else if !raw_input.is_null() {
        return false;
    }
    if let Some(locs) = locations.as_array() {
        for loc in locs {
            let Some(path) = loc.get("path").and_then(Value::as_str) else {
                continue;
            };
            if !path_allowed_in_roots(path, default_workdir, policy) {
                return false;
            }
            found = true;
        }
    }
    if !found {
        // 仅当调用方省略 path 且默认工作目录本身就在某个受托项目根内时（单项目或模型切到项目 cwd），才放行默认目录检索。
        let cwd_str = default_workdir.to_string_lossy();
        if path_allowed_in_roots(&cwd_str, default_workdir, policy) {
            return true;
        }
    }
    found
}

/// 跨 4 后端检查全部写/改路径字段：允许写入 `project_roots` 或 `sandbox_dir/.tmp-*.json` 瞬时载荷。
pub fn staff_write_allowed_in_policy(
    raw_input: &Value,
    policy: &StaffSandboxPolicy,
    default_workdir: &Path,
) -> bool {
    if !policy.allow_write {
        return false;
    }
    let Some(object) = raw_input.as_object() else {
        return false;
    };
    if has_command_smuggling(object) {
        return false;
    }
    let mut found = false;
    for key in [
        "file_path",
        "path",
        "Path",
        "filePath",
        "TargetFile",
        "AbsolutePath",
    ] {
        let Some(value) = object.get(key) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let Some(path) = value.as_str() else {
            return false;
        };
        if !path_allowed_for_write(path, default_workdir, policy)
            && !is_sandbox_tmp_json(path, default_workdir, &policy.sandbox_dir)
        {
            return false;
        }
        found = true;
    }
    found
}

fn all_commands(raw_input: &Value) -> Option<Vec<&str>> {
    if let Some(text) = raw_input.as_str() {
        return Some(vec![text]);
    }
    let object = raw_input.as_object()?;
    let mut out = Vec::new();
    for key in ["command", "normaShellCommand", "CommandLine"] {
        let Some(value) = object.get(key) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let text = if key == "command" {
            value
                .as_str()
                .or_else(|| value.get("normaShellCommand").and_then(Value::as_str))?
        } else {
            value.as_str()?
        };
        out.push(text);
    }
    Some(out)
}

pub(super) fn command_allowed(command: &str, norma_bin: &Path) -> bool {
    if !norma_bin.is_absolute() || command.contains('\0') {
        return false;
    }
    let Some(body) = peel_shell(command) else {
        return false;
    };
    let Some(argv) = split_argv(&body) else {
        return false;
    };
    argv.first().is_some_and(|bin| Path::new(bin) == norma_bin)
        && argv.get(1).is_some_and(|arg| arg == "brain")
}

/// 项目外的 Read 拒绝。`cwd` 必须为绝对路径；若 `cwd` 实际存在，按 POSIX 语义逐段展开
/// 符号链接再处理 `..`，防止 `link/../outside` 在词法折叠时绕过目录边界，也阻止越界符号链接 fail-open。
#[cfg(test)]
pub(super) fn read_inside_project(path: &str, cwd: &Path) -> bool {
    if path.is_empty() || path.contains('\0') || !cwd.is_absolute() {
        return false;
    }
    let joined = if Path::new(path).is_absolute() {
        PathBuf::from(path)
    } else {
        cwd.join(path)
    };
    if let Ok(real_cwd) = cwd.canonicalize() {
        let Some(real_full) = resolve_real_path(&joined) else {
            return false;
        };
        return real_full.starts_with(&real_cwd);
    }
    lexical(&joined).starts_with(lexical(cwd))
}

fn peel_shell(command: &str) -> Option<String> {
    let argv = split_argv(command)?;
    if argv.len() == 3 && is_zsh(&argv[0]) && (argv[1] == "-lc" || argv[1] == "-c") {
        return Some(argv[2].clone());
    }
    Some(command.to_owned())
}

fn is_zsh(bin: &str) -> bool {
    matches!(bin, "zsh" | "/bin/zsh")
}

/// 只接受字面量参数。单双引号的展开规则不同；外层 zsh 和命令正文各解析一次。
fn split_argv(input: &str) -> Option<Vec<String>> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut chars = input.chars().peekable();
    let mut in_arg = false;
    let mut quote = None;
    while let Some(ch) = chars.next() {
        if quote == Some(ch) {
            quote = None;
            in_arg = true;
            continue;
        }
        if quote == Some('\'') {
            current.push(ch);
            continue;
        }
        if quote == Some('"') {
            match ch {
                '$' | '`' | '!' => return None,
                '\\' => match chars.next()? {
                    '\n' | '\r' => return None,
                    next @ ('$' | '`' | '"' | '\\') => current.push(next),
                    next => {
                        current.push('\\');
                        current.push(next);
                    }
                },
                _ => current.push(ch),
            }
            continue;
        }
        if ch == '\\' {
            let escaped = chars.next()?;
            if matches!(escaped, '\n' | '\r') {
                return None;
            }
            current.push(escaped);
            in_arg = true;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            in_arg = true;
            continue;
        }
        if matches!(ch, ' ' | '\t') {
            if in_arg {
                args.push(std::mem::take(&mut current));
                in_arg = false;
            }
            continue;
        }
        // Only a long option can use an unquoted `=`; it cannot start a shell assignment.
        let option_value = ch == '='
            && current.strip_prefix("--").is_some_and(|option| {
                !option.is_empty()
                    && option
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        if ch.is_ascii()
            && !ch.is_ascii_alphanumeric()
            && !"-_:./@%+,".contains(ch)
            && !option_value
        {
            return None;
        }
        current.push(ch);
        in_arg = true;
    }
    if quote.is_some() {
        return None;
    }
    if in_arg {
        args.push(current);
    }
    Some(args)
}

#[cfg(test)]
#[path = "../../tests/unit/staff_shell_tests.rs"]
mod staff_shell_tests;
