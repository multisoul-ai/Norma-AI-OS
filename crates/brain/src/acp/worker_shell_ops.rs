//! `worker_shell` 的文件/删除/数据库/脚本/网络/构建与未知命令校验器。

use super::{
    contains_outside_os_path, eval_statement, shell_path_allowed, Heredoc, ShellCommand,
    StaffSandboxPolicy, Word,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(super) fn check_find(
    args: &[Word],
    workdir: &mut PathBuf,
    sandbox: &StaffSandboxPolicy,
    local_vars: &mut HashSet<String>,
    depth: usize,
) -> Result<(), String> {
    let mut i = 0;
    let mut in_expr = false;
    while i < args.len() {
        let s = args[i].text.as_str();
        if !in_expr {
            if matches!(s, "-P" | "-s" | "-x" | "-E" | "-d") {
                i += 1;
                continue;
            }
            if s.starts_with('-') || matches!(s, "!" | "(" | ")") {
                in_expr = true;
            } else {
                if !shell_path_allowed(s, workdir, sandbox, false, local_vars) {
                    return Err(format!("find 目标路径超出白名单：{s}"));
                }
                i += 1;
                continue;
            }
        }
        match s {
            "-L" | "-H" | "-follow" | "-f" => return Err(format!("find 禁止危险参数：{s}")),
            "-delete" => return Err("find -delete 需人工确认".into()),
            "-exec" | "-execdir" | "-ok" | "-okdir" => {
                let start = i + 1;
                let mut end = start;
                while end < args.len() && !matches!(args[end].text.as_str(), ";" | "+") {
                    end += 1;
                }
                if end > start {
                    let inner = ShellCommand {
                        argv: args[start..end].to_vec(),
                        ..ShellCommand::default()
                    };
                    eval_statement(&inner, workdir, sandbox, local_vars, depth + 1)?;
                }
                i = end + 1;
            }
            "-name" | "-iname" | "-path" | "-ipath" | "-regex" | "-iregex" | "-type"
            | "-maxdepth" | "-mindepth" | "-size" | "-mtime" | "-newer" => i += 2,
            _ => {
                if (s.starts_with('/') || s.starts_with('~') || s.contains(".."))
                    && !shell_path_allowed(s, workdir, sandbox, false, local_vars)
                {
                    return Err(format!("find 参数超出白名单：{s}"));
                }
                i += 1;
            }
        }
    }
    Ok(())
}

pub(super) fn check_write_cmd(
    base: &str,
    args: &[Word],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    let mut after_dd = false;
    let mut positionals = Vec::new();
    for w in args {
        let s = w.text.as_str();
        if !after_dd && s == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && s.starts_with('-') {
            continue;
        }
        positionals.push(s);
    }
    if base == "chmod" {
        let Some((mode, files)) = positionals.split_first() else {
            return Ok(());
        };
        if mode.contains("+s") || (mode.len() == 4 && mode.starts_with(['2', '4', '6', '7'])) {
            return Err(format!("chmod 禁止提权模式：{mode}"));
        }
        for p in files {
            if !shell_path_allowed(p, workdir, sandbox, true, local_vars) {
                return Err(format!("chmod 目标超出项目白名单：{p}"));
            }
        }
        return Ok(());
    }
    for (idx, p) in positionals.iter().enumerate() {
        let for_write = matches!(base, "mkdir" | "touch" | "tee") || idx + 1 == positionals.len();
        if !shell_path_allowed(p, workdir, sandbox, for_write, local_vars) {
            return Err(format!("{base} 路径超出项目白名单或受保护：{p}"));
        }
    }
    Ok(())
}

pub(super) fn check_read_cmd(
    base: &str,
    args: &[Word],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    let (mut expect_val, mut expect_out, mut after_dd) = (false, false, false);
    for w in args {
        let s = w.text.as_str();
        if expect_val {
            expect_val = false;
            continue;
        }
        if expect_out {
            expect_out = false;
            if !shell_path_allowed(s, workdir, sandbox, true, local_vars) {
                return Err(format!("{base} 输出路径超出白名单：{s}"));
            }
            continue;
        }
        if !after_dd && s == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && s.starts_with('-') {
            if base == "sort" && matches!(s, "-o" | "--output") {
                expect_out = true;
            } else if matches!(
                (base, s),
                ("head" | "tail", "-n" | "-c")
                    | ("cut", "-d" | "-f" | "-c")
                    | ("sort", "-k" | "-t")
                    | ("tree", "-L" | "-I" | "-P")
                    | ("fold" | "fmt", "-w")
            ) {
                expect_val = true;
            }
            continue;
        }
        if s != "-" && !shell_path_allowed(s, workdir, sandbox, false, local_vars) {
            return Err(format!("命令引用项目目录外路径：{s}"));
        }
    }
    Ok(())
}

pub(super) fn check_script_cmd(
    args: &[Word],
    heredocs: &[Heredoc],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    let mut i = 0;
    while i < args.len() {
        let s = args[i].text.as_str();
        if matches!(s, "-c" | "-e" | "--eval" | "-p") {
            let code = args.get(i + 1).ok_or("脚本内联参数缺失")?;
            return check_inline_code(&code.text, workdir, sandbox);
        }
        if s == "--" {
            i += 1;
            break;
        }
        if !s.starts_with('-') || s == "-" {
            break;
        }
        i += 1;
    }
    if let Some(script) = args.get(i) {
        if script.text == "-" {
            for doc in heredocs {
                check_inline_code(&doc.body, workdir, sandbox)?;
            }
            return Ok(());
        }
        if !shell_path_allowed(&script.text, workdir, sandbox, false, local_vars) {
            return Err(format!("脚本路径超出白名单：{}", script.text));
        }
        return check_project_args(&args[i + 1..], workdir, sandbox, local_vars);
    }
    for doc in heredocs {
        check_inline_code(&doc.body, workdir, sandbox)?;
    }
    Ok(())
}

fn check_inline_code(
    code: &str,
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
) -> Result<(), String> {
    if !code.trim().starts_with("print(")
        || !code.trim().ends_with(')')
        || code.matches('(').count() != 1
        || code.contains([';', '\n'])
    {
        return Err("无法核实内联脚本影响".into());
    }
    let lower = code.to_ascii_lowercase();
    for pat in [
        "rm -rf /",
        "rm -fr /",
        "drop table",
        "drop database",
        "sudo ",
        "~/.ssh",
    ] {
        if lower.contains(pat) {
            return Err(format!("内联脚本命中高危特征：{pat}"));
        }
    }
    if contains_outside_os_path(code, workdir, sandbox) {
        return Err("内联脚本引用敏感或项目目录外路径".into());
    }
    Ok(())
}

/// Cargo 内联配置既可能是普通编译选项，也可以替换编译器及执行器。
pub(super) fn check_cargo(
    args: &[Word],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    let mut config = false;
    for word in args {
        let s = word.text.as_str();
        let option = if config {
            Some(s)
        } else {
            s.strip_prefix("--config=")
        };
        config = s == "--config";
        if let Some(option) = option {
            if option.contains('=') && !option.starts_with("profile.") {
                return Err("Cargo 配置覆盖需确认".into());
            }
        }
    }
    check_project_args(args, workdir, sandbox, local_vars)
}

pub(super) fn check_project_args(
    args: &[Word],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    for (i, w) in args.iter().enumerate() {
        let arg = w.text.as_str();
        let (key, value) = arg
            .split_once('=')
            .filter(|(key, _)| key.starts_with('-') && !key.contains('/'))
            .unwrap_or((arg, arg));
        // 全局选项可以出现在发布动作之前。release 还常用作构建目录和测试名。
        if (i == 0 && key == "release")
            || matches!(
                key,
                "publish"
                    | "unpublish"
                    | "deploy"
                    | "push"
                    | "yank"
                    | "login"
                    | "logout"
                    | "upload"
                    | "--global"
                    | "-g"
                    | "--deploy"
                    | "--exec"
                    | "--eval"
                    | "--command"
            )
            || arg.contains("://")
        {
            return Err("此命令涉及外部变更或额外执行".into());
        }
        // 未知工具可能把 -fpath 当作文件名或带值短选项，两种路径都要校验。
        let attached = arg
            .strip_prefix('-')
            .and_then(|s| s.strip_prefix(|c: char| c.is_ascii_alphabetic()))
            .filter(|s| !s.starts_with('='));
        for path in std::iter::once(value).chain(attached) {
            if !path.is_empty()
                && (path.contains(['`', '\n'])
                    || !shell_path_allowed(path, workdir, sandbox, true, local_vars))
            {
                return Err(format!("命令参数超出项目范围或受保护：{path}"));
            }
        }
    }
    Ok(())
}
