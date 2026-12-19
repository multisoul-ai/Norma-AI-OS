//! 幕僚会话的工具门禁。主会话和审批会话不走这里。
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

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

/// 检查 `rawInput` 中所有存在的读路径字段，全部必须落在项目目录内。
pub(super) fn staff_read_allowed(raw_input: &Value, cwd: &Path) -> bool {
    let Some(object) = raw_input.as_object() else {
        return false;
    };
    let mut found = false;
    for key in ["file_path", "path", "Path", "filePath", "notebook_path"] {
        let Some(value) = object.get(key) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let Some(path) = value.as_str() else {
            return false;
        };
        if !read_inside_project(path, cwd) {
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

/// 逐段解析真实路径：先展开已存在的符号链接，再在真实路径上应用 `..`。
/// 遇到悬空符号链接或无权限目录一律返回 `None`（fail-closed）。
fn resolve_real_path(path: &Path) -> Option<PathBuf> {
    if let Ok(real) = path.canonicalize() {
        return Some(real);
    }
    let mut resolved = PathBuf::new();
    let mut missing = false;
    for part in path.components() {
        match part {
            Component::Prefix(prefix) => resolved.push(prefix.as_os_str()),
            Component::RootDir => resolved.push(part.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !missing {
                    let meta = std::fs::symlink_metadata(&resolved).ok()?;
                    if meta.file_type().is_symlink() {
                        return None;
                    }
                }
                resolved.pop();
                if missing && std::fs::symlink_metadata(&resolved).is_ok() {
                    resolved = resolved.canonicalize().ok()?;
                    missing = false;
                }
            }
            Component::Normal(name) => {
                resolved.push(name);
                if missing {
                    continue;
                }
                match resolved.canonicalize() {
                    Ok(real) => resolved = real,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        if std::fs::symlink_metadata(&resolved)
                            .is_ok_and(|meta| meta.file_type().is_symlink())
                        {
                            return None;
                        }
                        missing = true;
                    }
                    Err(_) => return None,
                }
            }
        }
    }
    Some(resolved)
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

fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
#[path = "../../tests/unit/staff_shell_tests.rs"]
mod staff_shell_tests;
