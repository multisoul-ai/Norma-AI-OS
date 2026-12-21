//! ACP MapWorker 结构化 Shell 权限评估：区分搜索内容/输出文本与真实文件系统路径。

#[path = "worker_shell_cmds.rs"]
mod cmds;
#[path = "worker_shell_ops.rs"]
mod ops;
#[path = "worker_shell_paths.rs"]
mod paths;

use super::staff_path_guard::is_sandbox_tmp_json;
use super::staff_shell::StaffSandboxPolicy;
use super::worker_shell_lex::{parse_shell, Heredoc, RedirKind, ShellCommand, Word};
pub(in crate::acp) use paths::expand_tilde;
pub(super) use paths::{
    contains_outside_os_path, is_sensitive_or_outside_value, join_resolved, shell_path_allowed,
    SAFE_DEV_PATHS, SAFE_SYS_PREFIXES,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_SHELL_DEPTH: usize = 4;
const DANGEROUS_PROGRAMS: [&str; 14] = [
    "sudo",
    "su",
    "doas",
    "pkexec",
    "dscl",
    "launchctl",
    "diskutil",
    "mkfs",
    "dd",
    "shutdown",
    "reboot",
    "halt",
    "chown",
    "killall",
];

pub(super) fn evaluate_shell_script(
    cmd: &str,
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
) -> Result<(), String> {
    let mut local_vars = HashSet::new();
    eval_script(cmd, workdir, sandbox, &mut local_vars, 0)
}

fn eval_script(
    cmd: &str,
    base_workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &mut HashSet<String>,
    depth: usize,
) -> Result<(), String> {
    if depth > MAX_SHELL_DEPTH {
        return Err("命令嵌套层级过深，需人工确认".into());
    }
    if cmd.len() > 65536
        || cmd.contains(['\0', '\r'])
        || cmd.contains("$'")
        || cmd.contains("<(")
        || cmd.contains(">(")
    {
        return Err("无法核实脚本展开后的目标".into());
    }
    let commands = parse_shell(cmd).map_err(|e| e.reason().to_owned())?;
    if commands.is_empty() {
        return Err("空命令".into());
    }
    let mut workdir = base_workdir.to_path_buf();
    let mut stack = Vec::new();
    for stmt in &commands {
        for _ in 0..stmt.subshell_enter {
            stack.push(workdir.clone());
        }
        eval_statement(stmt, &mut workdir, sandbox, local_vars, depth)?;
        for _ in 0..stmt.subshell_exit {
            if let Some(prev) = stack.pop() {
                workdir = prev;
            }
        }
    }
    Ok(())
}

pub(super) fn eval_statement(
    stmt: &ShellCommand,
    workdir: &mut PathBuf,
    sandbox: &StaffSandboxPolicy,
    local_vars: &mut HashSet<String>,
    depth: usize,
) -> Result<(), String> {
    if depth > MAX_SHELL_DEPTH {
        return Err("命令嵌套层级过深".into());
    }
    for (name, val) in &stmt.env_assignments {
        if !matches!(
            name.as_str(),
            "__HERESTRING__"
                | "RUST_LOG"
                | "RUST_BACKTRACE"
                | "CI"
                | "NO_COLOR"
                | "LANG"
                | "LC_ALL"
        ) {
            return Err("无法核实环境覆盖".into());
        }
        check_subs(&val.substitutions, workdir, sandbox, local_vars, depth)?;
        if name != "__HERESTRING__" {
            if is_sensitive_or_outside_value(&val.text, workdir, sandbox) {
                return Err(format!("环境变量赋值涉及敏感或项目外路径：{name}"));
            }
            local_vars.insert(name.clone());
        }
    }
    for var in &stmt.for_vars {
        local_vars.insert(var.clone());
    }
    for item in &stmt.for_items {
        check_subs(&item.substitutions, workdir, sandbox, local_vars, depth)?;
        if !shell_path_allowed(&item.text, workdir, sandbox, false, local_vars) {
            return Err(format!("循环目标超出项目白名单：{}", item.text));
        }
    }
    for redir in &stmt.redirects {
        check_subs(
            &redir.target.substitutions,
            workdir,
            sandbox,
            local_vars,
            depth,
        )?;
        let target = redir.target.text.as_str();
        if SAFE_DEV_PATHS.contains(&target) {
            continue;
        }
        let for_write = redir.kind == RedirKind::Write;
        if for_write && !sandbox.allow_write {
            return Err("只读任务不允许重定向写入".into());
        }
        if !shell_path_allowed(target, workdir, sandbox, for_write, local_vars) {
            return Err(format!("重定向路径超出项目白名单或受保护：{target}"));
        }
    }
    for w in &stmt.argv {
        check_subs(&w.substitutions, workdir, sandbox, local_vars, depth)?;
    }
    for doc in &stmt.heredocs {
        check_subs(&doc.substitutions, workdir, sandbox, local_vars, depth)?;
    }
    let Some((prog_word, rest)) = unwrap_wrappers(&stmt.argv) else {
        return Ok(());
    };
    let prog = prog_word.text.as_str();
    let base = basename(prog);
    if matches!(base, "env" | "xargs") {
        return Err("需逐条校验命令".into());
    }
    if stmt.piped_from && is_shell_bin(base) {
        return Err("命中高危命令模式：管道执行 Shell".into());
    }
    if Path::new(prog) == sandbox.norma_bin && rest.first().is_some_and(|w| w.text == "brain") {
        return check_norma_cli(rest, workdir, sandbox, local_vars);
    }
    if prog.contains('/')
        && (!SAFE_SYS_PREFIXES
            .iter()
            .any(|p| prog.strip_prefix(p).is_some_and(|name| !name.contains('/')))
            || prog.contains(".."))
    {
        return Err(format!("无法核实可执行文件：{prog}"));
    }
    if DANGEROUS_PROGRAMS.contains(&base) {
        return Err(format!("命中高危提权或系统命令：{base}"));
    }
    if is_shell_bin(base) {
        return check_shell_invoc(rest, &stmt.heredocs, workdir, sandbox, local_vars, depth);
    }
    if matches!(base, "cd" | "pushd") {
        let Some(target) = rest.iter().find(|w| w.text != "--") else {
            return Err("cd 无目标目录或切换到家目录需人工确认".into());
        };
        if target.text == "-"
            || !shell_path_allowed(&target.text, workdir, sandbox, false, local_vars)
        {
            return Err(format!("切换工作目录超出项目白名单：{}", target.text));
        }
        *workdir = join_resolved(workdir, &target.text);
        return Ok(());
    }
    dispatch_command(
        base,
        rest,
        &stmt.heredocs,
        workdir,
        sandbox,
        local_vars,
        depth,
    )
}

fn dispatch_command(
    base: &str,
    rest: &[Word],
    heredocs: &[Heredoc],
    workdir: &mut PathBuf,
    sandbox: &StaffSandboxPolicy,
    local_vars: &mut HashSet<String>,
    depth: usize,
) -> Result<(), String> {
    if !sandbox.allow_write
        && !matches!(
            base,
            "echo"
                | "printf"
                | "true"
                | "false"
                | ":"
                | "pwd"
                | "tr"
                | "rg"
                | "grep"
                | "egrep"
                | "fgrep"
                | "git"
                | "cat"
                | "head"
                | "tail"
                | "wc"
                | "nl"
                | "ls"
                | "stat"
                | "file"
                | "diff"
                | "cmp"
                | "readlink"
                | "realpath"
                | "basename"
                | "dirname"
                | "du"
                | "strings"
                | "cut"
        )
    {
        return Err("只读任务不允许执行写入操作".into());
    }
    match base {
        "echo" | "printf" | "true" | "false" | ":" | "pwd" | "tr" => Ok(()),
        "rg" | "grep" | "egrep" | "fgrep" | "ag" | "ack" => {
            cmds::check_search_args(rest, workdir, sandbox, local_vars)
        }
        "sed" => cmds::check_sed(rest, workdir, sandbox, local_vars),
        "awk" | "gawk" | "mawk" => cmds::check_awk(rest, workdir, sandbox, local_vars),
        "jq" => cmds::check_jq(rest, workdir, sandbox, local_vars),

        "git" => cmds::check_git(rest, workdir, sandbox, local_vars),
        "find" => ops::check_find(rest, workdir, sandbox, local_vars, depth),
        "cp" | "mv" | "mkdir" | "touch" | "ln" | "chmod" | "tee" | "install" => {
            ops::check_write_cmd(base, rest, workdir, sandbox, local_vars)
        }
        "cat" | "head" | "tail" | "wc" | "nl" | "ls" | "tree" | "stat" | "file" | "diff"
        | "cmp" | "readlink" | "realpath" | "basename" | "dirname" | "du" | "strings"
        | "hexdump" | "xxd" | "od" | "bat" | "less" | "more" | "sort" | "uniq" | "cut"
        | "paste" | "column" | "rev" | "fold" | "fmt" => {
            ops::check_read_cmd(base, rest, workdir, sandbox, local_vars)
        }
        "python" | "python3" | "node" | "deno" | "bun" | "ruby" | "perl" => {
            ops::check_script_cmd(rest, heredocs, workdir, sandbox, local_vars)
        }

        "cargo" | "rustc" | "rustfmt" | "npm" | "pnpm" | "yarn" | "npx" | "bunx" | "pytest"
        | "swift" | "swiftc" | "go" | "make" | "cmake" | "ninja" | "tsc" | "eslint"
        | "prettier" | "vitest" | "jest" | "uv" | "pip" | "pip3" | "tar" | "zip" | "unzip"
        | "gzip" | "gunzip" => ops::check_dev_cmd(rest, workdir, sandbox, local_vars),
        _ => Err(format!("操作超出派发范围：{base}")),
    }
}

fn check_subs(
    subs: &[String],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &mut HashSet<String>,
    depth: usize,
) -> Result<(), String> {
    for sub in subs {
        eval_script(sub, workdir, sandbox, local_vars, depth + 1)?;
    }
    Ok(())
}

fn unwrap_wrappers(argv: &[Word]) -> Option<(&Word, &[Word])> {
    let mut i = 0;
    while i < argv.len() {
        let name = basename(&argv[i].text);
        match name {
            "command" | "nohup" | "exec" | "time" => {
                i += 1;
                while i < argv.len() && argv[i].text.starts_with('-') {
                    let is_dd = argv[i].text == "--";
                    i += 1;
                    if is_dd {
                        break;
                    }
                }
            }
            "nice" | "timeout" => {
                i += 1;
                while i < argv.len() && argv[i].text.starts_with('-') {
                    i += if matches!(argv[i].text.as_str(), "-n" | "-s" | "-k") {
                        2
                    } else {
                        1
                    };
                }
                if name == "timeout" && i < argv.len() {
                    i += 1;
                }
            }
            _ => return Some((&argv[i], &argv[i + 1..])),
        }
    }
    None
}

fn check_norma_cli(
    args: &[Word],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &HashSet<String>,
) -> Result<(), String> {
    let mut expect_json_file = false;
    let mut expect_text = false;
    for w in args {
        let s = w.text.as_str();
        if expect_json_file {
            expect_json_file = false;
            if !shell_path_allowed(s, workdir, sandbox, false, local_vars)
                && !is_sandbox_tmp_json(s, workdir, &sandbox.sandbox_dir)
            {
                return Err(format!("norma --json-file 路径超出白名单：{s}"));
            }
            continue;
        }
        if expect_text {
            expect_text = false;
            continue;
        }
        if s == "--json-file" {
            expect_json_file = true;
        } else if let Some(val) = s.strip_prefix("--json-file=") {
            if !shell_path_allowed(val, workdir, sandbox, false, local_vars)
                && !is_sandbox_tmp_json(val, workdir, &sandbox.sandbox_dir)
            {
                return Err(format!("norma --json-file 路径超出白名单：{val}"));
            }
        } else if matches!(
            s,
            "--summary"
                | "--text"
                | "--prompt"
                | "--title"
                | "--note"
                | "--why"
                | "--reason"
                | "--json"
        ) {
            expect_text = true;
        } else if !s.starts_with("--") && is_sensitive_or_outside_value(s, workdir, sandbox) {
            return Err(format!("norma 参数涉及敏感或项目外路径：{s}"));
        }
    }
    Ok(())
}

fn check_shell_invoc(
    args: &[Word],
    heredocs: &[Heredoc],
    workdir: &Path,
    sandbox: &StaffSandboxPolicy,
    local_vars: &mut HashSet<String>,
    depth: usize,
) -> Result<(), String> {
    let mut i = 0;
    while i < args.len() {
        let s = args[i].text.as_str();
        if s == "--" {
            i += 1;
            break;
        }
        if s.starts_with('-') && !s.starts_with("--") && s[1..].contains('c') {
            let script = args.get(i + 1).ok_or("Shell -c 缺少脚本参数")?;
            return eval_script(&script.text, workdir, sandbox, local_vars, depth + 1);
        }
        if s == "-o" {
            i += 2;
            continue;
        }
        if !s.starts_with('-') {
            break;
        }
        i += 1;
    }
    if !sandbox.allow_write {
        return Err("只读任务不能运行脚本文件".into());
    }
    if let Some(script_path) = args.get(i) {
        if script_path.text != "-"
            && !shell_path_allowed(&script_path.text, workdir, sandbox, false, local_vars)
        {
            return Err(format!(
                "Shell 脚本路径超出项目白名单：{}",
                script_path.text
            ));
        }
        return Ok(());
    }
    for doc in heredocs {
        eval_script(&doc.body, workdir, sandbox, local_vars, depth + 1)?;
    }
    Ok(())
}

fn is_shell_bin(name: &str) -> bool {
    matches!(name, "sh" | "bash" | "zsh" | "dash" | "ksh")
}

fn basename(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
}
