//! `worker_shell` 的搜索、git 与文本流命令校验器。

use super::{
    contains_outside_os_path, join_resolved, shell_path_allowed, StaffSandboxPolicy, Word,
};
use std::collections::HashSet;
use std::path::Path;

pub(super) fn check_search_args(
    args: &[Word],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    let mut expect_pattern = false;
    let mut expect_file = false;
    let mut expect_other = false;
    let mut has_pattern = false;
    let mut after_dd = false;
    let mut positionals = Vec::new();
    for w in args {
        let s = w.text.as_str();
        if expect_pattern {
            expect_pattern = false;
            continue;
        }
        if expect_file {
            expect_file = false;
            if !shell_path_allowed(s, workdir, sandbox, false, local_vars) {
                return Err(format!("搜索规则文件路径超出项目白名单：{s}"));
            }
            continue;
        }
        if expect_other {
            expect_other = false;
            continue;
        }
        if !after_dd && s == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && s.starts_with('-') {
            if s == "--pre"
                || s.starts_with("--pre=")
                || s == "--pre-glob"
                || s == "-L"
                || s == "--follow"
            {
                return Err(format!("搜索命令禁止危险参数：{s}"));
            }
            if s == "--files" {
                has_pattern = true;
            } else if matches!(s, "-e" | "--regexp") {
                has_pattern = true;
                expect_pattern = true;
            } else if s.starts_with("--regexp=") || (s.starts_with("-e") && s.len() > 2) {
                has_pattern = true;
            } else if matches!(
                s,
                "-f" | "--file" | "--ignore-file" | "--exclude-from" | "--include-from"
            ) {
                if matches!(s, "-f" | "--file") {
                    has_pattern = true;
                }
                expect_file = true;
            } else if let Some(val) = s
                .strip_prefix("--file=")
                .or_else(|| s.strip_prefix("--ignore-file="))
                .or_else(|| s.strip_prefix("--exclude-from="))
                .or_else(|| s.strip_prefix("--include-from="))
            {
                has_pattern = has_pattern || s.starts_with("--file=");
                if !shell_path_allowed(val, workdir, sandbox, false, local_vars) {
                    return Err(format!("搜索规则文件路径超出项目白名单：{val}"));
                }
            } else if let Some(val) = s.strip_prefix("-f").filter(|v| !v.is_empty()) {
                has_pattern = true;
                if !shell_path_allowed(val, workdir, sandbox, false, local_vars) {
                    return Err(format!("搜索规则文件路径超出项目白名单：{val}"));
                }
            } else if matches!(
                s,
                "-g" | "--glob"
                    | "-t"
                    | "--type"
                    | "-T"
                    | "--type-not"
                    | "-A"
                    | "-B"
                    | "-C"
                    | "-m"
                    | "--max-count"
                    | "--max-depth"
                    | "--include"
                    | "--exclude"
                    | "--exclude-dir"
            ) {
                expect_other = true;
            }
            continue;
        }
        positionals.push(s);
    }
    let paths = if has_pattern || positionals.is_empty() {
        &positionals[..]
    } else {
        &positionals[1..]
    };
    for p in paths {
        if !shell_path_allowed(p, workdir, sandbox, false, local_vars) {
            return Err(format!("搜索目标路径超出项目白名单：{p}"));
        }
    }
    Ok(())
}

pub(super) fn check_git(
    args: &[Word],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    let mut git_dir = workdir.to_path_buf();
    let mut i = 0;
    while i < args.len() {
        let s = args[i].text.as_str();
        if !s.starts_with('-') {
            break;
        }
        match s {
            "-C" => {
                let dir = args.get(i + 1).ok_or("git -C 缺少路径")?;
                if !shell_path_allowed(&dir.text, &git_dir, sandbox, false, local_vars) {
                    return Err(format!("git -C 目标超出项目白名单：{}", dir.text));
                }
                git_dir = join_resolved(&git_dir, &dir.text);
                i += 2;
            }
            "--no-pager" | "--literal-pathspecs" => i += 1,
            _ => return Err("git 全局配置覆盖需确认".into()),
        }
    }
    let Some(sub) = args.get(i).map(|w| w.text.as_str()) else {
        return Ok(());
    };
    let rest = &args[i + 1..];
    if sub == "grep" {
        return check_search_args(rest, &git_dir, sandbox, local_vars);
    }
    let read = matches!(
        sub,
        "status"
            | "diff"
            | "log"
            | "show"
            | "rev-parse"
            | "ls-files"
            | "blame"
            | "shortlog"
            | "describe"
            | "rev-list"
            | "ls-tree"
    ) || (matches!(sub, "branch" | "remote" | "worktree")
        && rest.iter().all(|w| {
            matches!(
                w.text.as_str(),
                "-v" | "-a" | "--show-current" | "list" | "--porcelain"
            )
        }));
    if (sub == "checkout" && !rest.first().is_some_and(|w| w.text == "-b"))
        || (sub == "restore"
            && (!rest.iter().any(|w| w.text == "--staged")
                || rest
                    .iter()
                    .any(|w| matches!(w.text.as_str(), "-W" | "--worktree"))))
    {
        return Err("覆盖工作区改动需确认".into());
    }
    let write = sandbox.allow_write
        && (matches!(
            sub,
            "add" | "commit" | "restore" | "switch" | "checkout" | "apply" | "mv"
        ) || sub == "worktree" && rest.first().is_some_and(|w| w.text == "add"));
    if !(read || write)
        || rest.iter().any(|w| {
            matches!(
                w.text.as_str(),
                "-f" | "--force" | "-B" | "--no-verify" | "--unsafe-paths" | "--exec"
            ) || w.text.starts_with("--exec=")
        })
    {
        return Err(format!("git {sub} 需用户确认"));
    }
    if rest
        .iter()
        .any(|w| w.text.starts_with("--output") || w.text.starts_with("-o"))
    {
        return Err("git 文件输出需单独校验".into());
    }
    let (mut expect_text, mut expect_path, mut no_index) = (false, false, false);
    for w in rest {
        let s = w.text.as_str();
        if expect_text {
            expect_text = false;
            continue;
        }
        if expect_path {
            expect_path = false;
            if !shell_path_allowed(s, &git_dir, sandbox, false, local_vars) {
                return Err(format!("git 路径参数超出项目白名单：{s}"));
            }
            continue;
        }
        match s {
            "--no-index" => no_index = true,
            "--ext-diff" | "--textconv" => return Err(format!("git 禁止危险参数：{s}")),
            "-m" | "--message" | "--grep" | "-S" | "-G" | "--format" | "--pretty" => {
                expect_text = true;
            }
            "-O" | "-X" | "--contents" | "--orderfile" | "--exclude-from" | "--mailmap" => {
                expect_path = true
            }
            _ if s.starts_with("--grep=")
                || s.starts_with("--message=")
                || s.starts_with("--format=")
                || s.starts_with("--pretty=") => {}
            _ if s.starts_with("--contents=")
                || s.starts_with("--orderfile=")
                || s.starts_with("--exclude-from=")
                || s.starts_with("--mailmap=") =>
            {
                let (_, val) = s.split_once('=').expect("has =");
                if !shell_path_allowed(val, &git_dir, sandbox, false, local_vars) {
                    return Err(format!("git 路径参数超出项目白名单：{val}"));
                }
            }
            _ if !s.starts_with('-')
                && (no_index || s.starts_with('/') || s.starts_with('~') || s.contains(".."))
                && !shell_path_allowed(s, &git_dir, sandbox, false, local_vars) =>
            {
                return Err(format!("git 路径超出项目白名单：{s}"));
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn check_sed(
    args: &[Word],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    let (mut in_place, mut has_script, mut expect_expr, mut expect_file) =
        (false, false, false, false);
    let mut positionals = Vec::new();
    for w in args {
        let s = w.text.as_str();
        if expect_expr {
            expect_expr = false;
            check_sed_script(s, workdir, sandbox, local_vars)?;
            continue;
        }
        if expect_file {
            expect_file = false;
            if !shell_path_allowed(s, workdir, sandbox, false, local_vars) {
                return Err(format!("sed 脚本文件超出白名单：{s}"));
            }
            continue;
        }
        if s == "-i" || s.starts_with("--in-place") || (s.starts_with("-i") && !s.starts_with("--"))
        {
            in_place = true;
        } else if matches!(s, "-e" | "--expression") {
            has_script = true;
            expect_expr = true;
        } else if matches!(s, "-f" | "--file") {
            has_script = true;
            expect_file = true;
        } else if !s.starts_with('-') {
            positionals.push(s);
        }
    }
    let files = if has_script {
        &positionals[..]
    } else if let Some((script, files)) = positionals.split_first() {
        check_sed_script(script, workdir, sandbox, local_vars)?;
        files
    } else {
        &[][..]
    };
    for p in files {
        if !shell_path_allowed(p, workdir, sandbox, in_place, local_vars) {
            return Err(format!("sed 目标文件超出白名单：{p}"));
        }
    }
    Ok(())
}

fn check_sed_script(
    script: &str,
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    for part in script.split([';', '\n']) {
        let trimmed = part.trim();
        if let Some(target) = trimmed
            .strip_prefix("w ")
            .or_else(|| trimmed.strip_prefix("r "))
        {
            let p = target.trim();
            if !p.is_empty()
                && !shell_path_allowed(p, workdir, sandbox, trimmed.starts_with("w "), local_vars)
            {
                return Err(format!("sed 读写目标超出白名单：{p}"));
            }
        }
    }
    Ok(())
}

pub(super) fn check_awk(
    args: &[Word],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    let (mut has_prog, mut expect_file, mut expect_other) = (false, false, false);
    let mut positionals = Vec::new();
    for w in args {
        let s = w.text.as_str();
        if expect_file {
            expect_file = false;
            if !shell_path_allowed(s, workdir, sandbox, false, local_vars) {
                return Err(format!("awk 脚本文件超出白名单：{s}"));
            }
            continue;
        }
        if expect_other {
            expect_other = false;
            continue;
        }
        if s == "-f" || s == "--file" {
            has_prog = true;
            expect_file = true;
        } else if matches!(s, "-F" | "-v") {
            expect_other = true;
        } else if !s.starts_with('-') {
            positionals.push(s);
        }
    }
    let files = if has_prog {
        &positionals[..]
    } else if let Some((prog, files)) = positionals.split_first() {
        if prog.contains("system(") || contains_outside_os_path(prog, workdir, sandbox) {
            return Err("awk 程序包含外部命令或受保护路径".into());
        }
        files
    } else {
        &[][..]
    };
    for p in files {
        if !shell_path_allowed(p, workdir, sandbox, false, local_vars) {
            return Err(format!("awk 目标文件超出白名单：{p}"));
        }
    }
    Ok(())
}

pub(super) fn check_jq(
    args: &[Word],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    let (mut has_prog, mut expect_file, mut expect_skip) = (false, false, false);
    let mut positionals = Vec::new();
    for w in args {
        let s = w.text.as_str();
        if expect_file {
            expect_file = false;
            if !shell_path_allowed(s, workdir, sandbox, false, local_vars) {
                return Err(format!("jq 文件参数超出白名单：{s}"));
            }
            continue;
        }
        if expect_skip {
            expect_skip = false;
            continue;
        }
        if matches!(s, "-f" | "--from-file" | "--rawfile" | "--slurpfile") {
            has_prog = has_prog || matches!(s, "-f" | "--from-file");
            expect_file = true;
        } else if matches!(s, "--arg" | "--argjson") {
            expect_skip = true;
        } else if !s.starts_with('-') {
            positionals.push(s);
        }
    }
    let files = if has_prog || positionals.is_empty() {
        &positionals[..]
    } else {
        &positionals[1..]
    };
    for p in files {
        if !shell_path_allowed(p, workdir, sandbox, false, local_vars) {
            return Err(format!("jq 目标文件超出白名单：{p}"));
        }
    }
    Ok(())
}
