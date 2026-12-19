//! D32：幕僚工作空间项目内的单条非串联只读检索命令白名单校验。
//!
//! 仅允许单个只读命令（`git` 只读子命令、`rg`、`ls`、`cat`、`head`、`tail`、`wc`、`tree`、`find` 只读模式），
//! 所有访问路径必须经符号链接规范化后落在 `policy.project_roots` 内，且严禁触碰 `brain_state_root`。

use super::staff_path_guard::path_allowed_in_roots;
use super::staff_shell::StaffSandboxPolicy;
use std::path::{Path, PathBuf};

const GIT_READONLY_SUBCOMMANDS: &[&str] = &[
    "status",
    "log",
    "diff",
    "show",
    "rev-parse",
    "ls-files",
    "blame",
    "shortlog",
    "describe",
    "branch",
];

/// 校验单个已拆词（无管道、重定向、命令替换、分号）的只读检索命令是否允许放行。
pub(super) fn readonly_command_allowed(
    argv: &[String],
    workdir: &Path,
    policy: &StaffSandboxPolicy,
) -> bool {
    let Some(program) = argv.first() else {
        return false;
    };
    let name = Path::new(program)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(program.as_str());
    let args = &argv[1..];
    match name {
        "git" => git_readonly_allowed(args, workdir, policy),
        "rg" => rg_readonly_allowed(args, workdir, policy),
        "ls" | "tree" => listing_readonly_allowed(name, args, workdir, policy),
        "cat" | "head" | "tail" | "wc" => file_reader_allowed(name, args, workdir, policy),
        "find" => find_readonly_allowed(args, workdir, policy),
        _ => false,
    }
}

fn git_readonly_allowed(args: &[String], workdir: &Path, policy: &StaffSandboxPolicy) -> bool {
    let mut repo_dir = workdir.to_path_buf();
    let mut idx = 0usize;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if !arg.starts_with('-') {
            break;
        }
        match arg {
            "-C" => {
                let Some(next) = args.get(idx + 1) else {
                    return false;
                };
                if !path_allowed_in_roots(next, &repo_dir, policy) {
                    return false;
                }
                repo_dir = resolve_joined(&repo_dir, next);
                idx += 2;
            }
            "--no-pager" | "-P" | "--paginate" => idx += 1,
            // 禁止覆盖 git config / pager / git-dir / work-tree / exec-path，防止任意命令执行或越界读。
            _ => return false,
        }
    }
    if !path_allowed_in_roots(".", &repo_dir, policy) {
        return false;
    }
    let Some(subcmd) = args.get(idx).map(String::as_str) else {
        return false;
    };
    if !GIT_READONLY_SUBCOMMANDS.contains(&subcmd) {
        return false;
    }
    let rest = &args[idx + 1..];
    for arg in rest {
        if matches!(
            arg.as_str(),
            "--no-index"
                | "--ext-diff"
                | "--textconv"
                | "-o"
                | "-O"
                | "-X"
                | "--output"
                | "--contents"
                | "--orderfile"
                | "--exclude-from"
                | "--mailmap"
        ) || arg.starts_with("--output=")
            || arg.starts_with("--contents=")
            || arg.starts_with("--orderfile=")
            || arg.starts_with("--exclude-from=")
            || arg.starts_with("--mailmap=")
            || (arg.starts_with("-O") && arg.len() > 2)
            || (arg.starts_with("-X") && arg.len() > 2)
        {
            return false;
        }
        if let Some((_, val)) = arg.split_once('=') {
            if (val.starts_with('/') || val.contains(".."))
                && !path_allowed_in_roots(val, &repo_dir, policy)
            {
                return false;
            }
        }
        if (arg.starts_with('/') || arg.contains(".."))
            && !path_allowed_in_roots(arg, &repo_dir, policy)
        {
            return false;
        }
    }
    if subcmd == "branch" {
        return git_branch_readonly_allowed(rest);
    }
    true
}

fn git_branch_readonly_allowed(args: &[String]) -> bool {
    let mut has_list_flag = false;
    for arg in args {
        if arg.starts_with('-') {
            let allowed_flag = matches!(
                arg.as_str(),
                "--list"
                    | "-l"
                    | "-a"
                    | "--all"
                    | "-r"
                    | "--remotes"
                    | "--show-current"
                    | "-v"
                    | "-vv"
                    | "--verbose"
                    | "--merged"
                    | "--no-merged"
                    | "--contains"
            ) || arg.starts_with("--sort=")
                || arg.starts_with("--format=");
            if !allowed_flag {
                return false;
            }
            has_list_flag = true;
        } else if !has_list_flag {
            // 未传 `--list` 时的位置参数会创建新分支，必须拒绝。
            return false;
        }
    }
    true
}

fn rg_readonly_allowed(args: &[String], workdir: &Path, policy: &StaffSandboxPolicy) -> bool {
    let mut expect_value: Option<&str> = None;
    let mut has_explicit_pattern = false;
    let mut after_double_dash = false;
    let mut positionals: Vec<&str> = Vec::new();
    for arg in args {
        if let Some(flag) = expect_value.take() {
            if matches!(flag, "-f" | "--file" | "--ignore-file")
                && !path_allowed_in_roots(arg, workdir, policy)
            {
                return false;
            }
            continue;
        }
        if !after_double_dash && arg == "--" {
            after_double_dash = true;
            continue;
        }
        if !after_double_dash && arg.starts_with('-') {
            if arg == "--pre"
                || arg.starts_with("--pre=")
                || arg == "--pre-glob"
                || arg.starts_with("--pre-glob=")
                || arg == "-L"
                || arg == "--follow"
            {
                return false;
            }
            if let Some(val) = arg
                .strip_prefix("--file=")
                .or_else(|| arg.strip_prefix("--ignore-file="))
            {
                if !path_allowed_in_roots(val, workdir, policy) {
                    return false;
                }
                if arg.starts_with("--file=") {
                    has_explicit_pattern = true;
                }
                continue;
            }
            if let Some(val) = arg.strip_prefix("-f").filter(|s| !s.is_empty()) {
                if !path_allowed_in_roots(val, workdir, policy) {
                    return false;
                }
                has_explicit_pattern = true;
                continue;
            }
            if arg == "-e" || arg == "--regexp" {
                has_explicit_pattern = true;
                expect_value = Some(arg.as_str());
                continue;
            }
            if arg.starts_with("--regexp=") || (arg.starts_with("-e") && arg.len() > 2) {
                has_explicit_pattern = true;
                continue;
            }
            if matches!(
                arg.as_str(),
                "-f" | "--file"
                    | "--ignore-file"
                    | "-g"
                    | "--glob"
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
            ) {
                if matches!(arg.as_str(), "-f" | "--file") {
                    has_explicit_pattern = true;
                }
                expect_value = Some(arg.as_str());
                continue;
            }
            // 仅放行已知无参只读短/长开关，拒绝未知组合开关防止 `-L` 或粘连 `-e`/`-f` 逃逸。
            let safe_flag = matches!(
                arg.as_str(),
                "-n" | "--line-number"
                    | "-N"
                    | "--no-line-number"
                    | "-i"
                    | "--ignore-case"
                    | "-S"
                    | "--smart-case"
                    | "-s"
                    | "--case-sensitive"
                    | "-l"
                    | "--files-with-matches"
                    | "-c"
                    | "--count"
                    | "-F"
                    | "--fixed-strings"
                    | "-w"
                    | "--word-regexp"
                    | "-v"
                    | "--invert-match"
                    | "-H"
                    | "--with-filename"
                    | "-I"
                    | "--no-filename"
                    | "-U"
                    | "--multiline"
                    | "--files"
                    | "--hidden"
                    | "--no-ignore"
                    | "--no-heading"
                    | "--vimgrep"
                    | "--json"
                    | "--stats"
            ) || arg.starts_with("--glob=")
                || arg.starts_with("--type=")
                || arg.starts_with("--type-not=")
                || arg.starts_with("--max-count=")
                || arg.starts_with("--max-depth=")
                || (arg.starts_with('-')
                    && !arg.starts_with("--")
                    && arg.len() > 2
                    && arg[1..].chars().all(|c| "niSsFwlcvHIU".contains(c)));
            if !safe_flag {
                return false;
            }
            continue;
        }
        positionals.push(arg.as_str());
    }
    if expect_value.is_some() {
        return false;
    }
    let paths = if has_explicit_pattern {
        &positionals[..]
    } else {
        if positionals.is_empty() {
            return false;
        }
        &positionals[1..]
    };
    if paths.is_empty() {
        return path_allowed_in_roots(".", workdir, policy);
    }
    paths
        .iter()
        .all(|path| path_allowed_in_roots(path, workdir, policy))
}

fn listing_readonly_allowed(
    name: &str,
    args: &[String],
    workdir: &Path,
    policy: &StaffSandboxPolicy,
) -> bool {
    let mut expect_value = false;
    let mut paths: Vec<&str> = Vec::new();
    let mut after_double_dash = false;
    for arg in args {
        if expect_value {
            expect_value = false;
            continue;
        }
        if !after_double_dash && arg == "--" {
            after_double_dash = true;
            continue;
        }
        if !after_double_dash && arg.starts_with('-') {
            if name == "tree"
                && (arg == "-o" || arg == "--output" || arg.starts_with("--output=") || arg == "-l")
            {
                return false;
            }
            if name == "ls"
                && (arg == "-L"
                    || (arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains('L')))
            {
                return false;
            }
            if name == "tree" && matches!(arg.as_str(), "-L" | "-I" | "-P") {
                expect_value = true;
            }
            continue;
        }
        paths.push(arg.as_str());
    }
    if expect_value {
        return false;
    }
    if paths.is_empty() {
        return path_allowed_in_roots(".", workdir, policy);
    }
    paths
        .iter()
        .all(|path| path_allowed_in_roots(path, workdir, policy))
}

fn file_reader_allowed(
    name: &str,
    args: &[String],
    workdir: &Path,
    policy: &StaffSandboxPolicy,
) -> bool {
    let mut expect_value = false;
    let mut paths: Vec<&str> = Vec::new();
    let mut after_double_dash = false;
    for arg in args {
        if expect_value {
            expect_value = false;
            continue;
        }
        if !after_double_dash && arg == "--" {
            after_double_dash = true;
            continue;
        }
        if !after_double_dash && arg.starts_with('-') {
            if name == "tail"
                && (arg == "-f" || arg == "-F" || arg == "--follow" || arg.starts_with("--follow="))
            {
                return false;
            }
            if matches!(name, "head" | "tail") && matches!(arg.as_str(), "-n" | "-c") {
                expect_value = true;
            }
            continue;
        }
        paths.push(arg.as_str());
    }
    if expect_value || paths.is_empty() {
        return false;
    }
    paths
        .iter()
        .all(|path| path_allowed_in_roots(path, workdir, policy))
}

fn find_readonly_allowed(args: &[String], workdir: &Path, policy: &StaffSandboxPolicy) -> bool {
    let mut paths: Vec<&str> = Vec::new();
    let mut in_expr = false;
    for arg in args {
        if !in_expr {
            if paths.is_empty() && matches!(arg.as_str(), "-P" | "-s" | "-x" | "-E" | "-d") {
                // macOS BSD `find` 前置无参选项允许出现在路径前，且不结束路径采集。
                continue;
            }
            if arg.starts_with('-') || matches!(arg.as_str(), "!" | "(" | ")") {
                in_expr = true;
            } else {
                paths.push(arg.as_str());
                continue;
            }
        }
        if matches!(
            arg.as_str(),
            "-delete"
                | "-exec"
                | "-execdir"
                | "-ok"
                | "-okdir"
                | "-fprint"
                | "-fprint0"
                | "-fprintf"
                | "-fls"
                | "-L"
                | "-H"
                | "-f"
                | "-follow"
        ) {
            return false;
        }
        if (arg.starts_with('/') || arg.contains(".."))
            && !path_allowed_in_roots(arg, workdir, policy)
        {
            return false;
        }
    }
    if paths.is_empty() {
        return path_allowed_in_roots(".", workdir, policy);
    }
    paths
        .iter()
        .all(|path| path_allowed_in_roots(path, workdir, policy))
}

fn resolve_joined(base: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}
