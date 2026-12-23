//! `worker_shell` 的路径白名单、家目录展开与敏感/OS 外部路径判定辅助函数。

use super::super::staff_path_guard::{path_allowed_for_write, path_allowed_in_roots};
use super::super::staff_shell::StaffSandboxPolicy;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(in crate::acp) const SAFE_SYS_PREFIXES: [&str; 7] = [
    "/bin/",
    "/usr/bin/",
    "/usr/local/bin/",
    "/opt/homebrew/",
    "/System/",
    "/Library/Developer/",
    "/Applications/Xcode.app/",
];
pub(in crate::acp) const SAFE_DEV_PATHS: [&str; 4] =
    ["/dev/null", "/dev/stdin", "/dev/stdout", "/dev/stderr"];
const OS_ROOT_PREFIXES: [&str; 9] = [
    "/etc/",
    "/private/",
    "/Users/",
    "/home/",
    "/var/",
    "/tmp/",
    "/Volumes/",
    "/root/",
    "/dev/",
];

pub(in crate::acp) fn expand_tilde(raw: &str) -> Option<String> {
    if raw == "~" {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        return home
            .is_absolute()
            .then(|| home.to_string_lossy().into_owned());
    }
    raw.strip_prefix("~/").and_then(|rest| {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        home.is_absolute()
            .then(|| home.join(rest).to_string_lossy().into_owned())
    })
}

/// GUI 宿主的 PATH 可能缺少 Cargo。只认宿主已有的绝对目录或配置的 Cargo 安装目录，
/// 不按家目录下的路径形状推断信任，也不允许用相对路径覆盖系统工具。
pub(super) fn extends_tool_path(value: &str) -> bool {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return false;
    };
    let cargo = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".cargo"))
        .join("bin");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut inherited = false;
    for entry in value.split(':') {
        if matches!(entry, "$PATH" | "${PATH}") {
            inherited = true;
            continue;
        }
        let dir = entry
            .strip_prefix("$HOME/")
            .or_else(|| entry.strip_prefix("${HOME}/"))
            .map_or_else(
                || PathBuf::from(entry),
                |s| home.join(s.trim_start_matches('/')),
            );
        if !dir.is_absolute()
            || !(std::env::split_paths(&path).any(|p| p == dir)
                || (dir == cargo && dir.canonicalize().is_ok_and(|p| p == dir)))
        {
            return false;
        }
    }
    inherited
}

pub(in crate::acp) fn shell_path_allowed(
    raw: &str,
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    for_write: bool,
    local_vars: &HashSet<String>,
) -> bool {
    if raw.is_empty() || raw.contains('\0') {
        return false;
    }
    if raw.starts_with('~') {
        let Some(expanded) = expand_tilde(raw) else {
            return false;
        };
        return if for_write {
            path_allowed_for_write(&expanded, workdir, sandbox)
        } else {
            path_allowed_in_roots(&expanded, workdir, sandbox)
        };
    }
    if raw.contains('$') {
        let upper = raw.to_ascii_uppercase();
        if upper.contains("$HOME")
            || upper.contains("${HOME}")
            || upper.contains("$TMPDIR")
            || upper.contains("${TMPDIR}")
            || upper.contains("$XDG_")
            || upper.contains("$SSH_")
            || raw.contains("..")
            || for_write
        {
            return false;
        }
        return leading_var_name(raw).is_some_and(|var| local_vars.contains(var));
    }
    if for_write {
        path_allowed_for_write(raw, workdir, sandbox)
    } else {
        path_allowed_in_roots(raw, workdir, sandbox)
    }
}

fn leading_var_name(raw: &str) -> Option<&str> {
    if let Some(rest) = raw.strip_prefix("${") {
        let name = &rest[..rest.find('}')?];
        return (!name.is_empty()).then_some(name);
    }
    let rest = raw.strip_prefix('$')?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    (end > 0).then_some(&rest[..end])
}

pub(in crate::acp) fn is_sensitive_or_outside_value(
    raw: &str,
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
) -> bool {
    if raw.contains("~/.ssh") {
        return true;
    }
    if let Some(brain) = &sandbox.brain_state_root {
        let brain_s = brain.to_string_lossy();
        if raw.contains(brain_s.as_ref()) && raw != sandbox.norma_bin.to_string_lossy() {
            return true;
        }
    }
    if raw.starts_with('~') {
        return !shell_path_allowed(raw, workdir, sandbox, false, &HashSet::new());
    }
    contains_outside_os_path(raw, workdir, sandbox)
}

pub(in crate::acp) fn contains_outside_os_path(
    text: &str,
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
) -> bool {
    if let Some(brain) = &sandbox.brain_state_root {
        let brain_s = brain.to_string_lossy();
        if text.contains(brain_s.as_ref()) && !text.contains(&*sandbox.norma_bin.to_string_lossy())
        {
            return true;
        }
    }
    for tok in text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '\'' | '"' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '=' | ':'
            )
    }) {
        if !tok.starts_with('/')
            || SAFE_DEV_PATHS.contains(&tok)
            || tok == sandbox.norma_bin.to_string_lossy()
        {
            continue;
        }
        if OS_ROOT_PREFIXES
            .iter()
            .any(|p| tok.starts_with(p) || tok == p.trim_end_matches('/'))
            && !path_allowed_in_roots(tok, workdir, sandbox)
        {
            return true;
        }
    }
    false
}

pub(in crate::acp) fn join_resolved(base: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

pub(in crate::acp) fn shell_join(parts: &[String]) -> String {
    parts
        .iter()
        .map(|p| {
            if !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./:@%+=,".contains(c))
            {
                p.clone()
            } else {
                format!("'{}'", p.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
