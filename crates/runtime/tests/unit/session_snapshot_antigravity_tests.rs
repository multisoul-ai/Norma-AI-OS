//! Antigravity CLI（agy 1.5.21）启动与恢复命令。

use std::path::Path;

use crate::nodes::agent::agent_command;
use crate::session_snapshot::{build_agent_resume_command, find_agent_session_id_for_profile};
use canvas::AgentProfile;

/// 有 hook 缓存的 conversationId 时，用已核实的 `--conversation <id>` 续接，
/// 并带上 agy 1.x 的 `--dangerously-skip-permissions`。
///
/// 数据构造：session_id 取 hooks.md 示例 `ec33ebf9-0cba-4100-8142-c61503f6c587`，
/// shell 为 /bin/zsh，不注入 hook 环境，cwd 为 /tmp/agy-ws。
/// 执行：build_agent_resume_command(Antigravity, ...)。
/// 预期：脚本以 `exec agy --dangerously-skip-permissions --conversation '<id>'` 收尾，
/// 并带官方安装提示；不得使用 `-c`（那会接到最近一次会话）。
#[test]
fn antigravity_resume_uses_conversation_id_and_skips_permissions() {
    let session_id = "ec33ebf9-0cba-4100-8142-c61503f6c587";
    let cmd = build_agent_resume_command(
        AgentProfile::Antigravity,
        "/bin/zsh",
        session_id,
        None,
        Some(Path::new("/tmp/agy-ws")),
    );
    assert_eq!(cmd.args.len(), 2, "恢复命令应是 -lic 加一条脚本");
    assert!(
        cmd.args[1].ends_with(&format!(
            "; exec agy --dangerously-skip-permissions --conversation '{session_id}'"
        )),
        "应按 conversation id 续接并跳过权限确认: {}",
        cmd.args[1]
    );
    assert!(
        cmd.args[1].contains("command -v agy")
            && cmd.args[1].contains("https://antigravity.google/cli/install.sh"),
        "未安装 agy 时应给出官方安装命令"
    );
    let joined = cmd.args.join(" ");
    assert!(
        !joined.contains(" -c") && !joined.contains("--continue"),
        "不得续接最近一次会话"
    );
    assert!(
        joined.contains("--dangerously-skip-permissions"),
        "恢复必须跳过工具权限确认"
    );
    assert_eq!(
        cmd.cwd.as_deref(),
        Some(Path::new("/tmp/agy-ws")),
        "恢复应复用保存的 cwd"
    );
}

/// 会话 ID 含单引号时必须转义。
///
/// 数据构造：session_id = "a'b;rm"，shell_quote 后为 'a'\''b;rm'。
/// 预期：命令以 `exec agy --dangerously-skip-permissions --conversation 'a'\''b;rm'` 结尾。
#[test]
fn antigravity_resume_quotes_hostile_session_id() {
    let cmd =
        build_agent_resume_command(AgentProfile::Antigravity, "/bin/zsh", "a'b;rm", None, None);
    assert!(
        cmd.args[1]
            .ends_with("exec agy --dangerously-skip-permissions --conversation 'a'\\''b;rm'"),
        "含单引号的会话 ID 必须被转义: {}",
        cmd.args[1]
    );
}

/// 默认启动是 `exec agy --dangerously-skip-permissions`。会话发现不扫描 ~/.gemini。
///
/// 数据构造：agent_command(Antigravity, 无 hook env)；对任意工作区做发现。
/// 预期：脚本以 `; exec agy --dangerously-skip-permissions` 收尾；
/// 不含 `--yolo`；发现结果为 None。
#[test]
fn antigravity_launch_skips_permissions_and_discovery_is_none() {
    let cmd = agent_command(AgentProfile::Antigravity, None);
    assert!(
        cmd.args[1].ends_with("; exec agy --dangerously-skip-permissions"),
        "默认启动必须以跳过权限的 exec agy 收尾: {}",
        cmd.args[1]
    );
    assert!(
        !cmd.args[1].contains("--yolo"),
        "不得改用 InfCode 的 --yolo"
    );
    assert_eq!(
        find_agent_session_id_for_profile(AgentProfile::Antigravity, Path::new("/tmp/agy-ws")),
        None,
        "会话 ID 只来自 hook 的 conversationId，不得扫描目录"
    );
}

/// agy 不在 PATH 时打印安装命令，而不是一闪而过的 command not found。
///
/// 数据构造：PATH=/usr/bin:/bin，SHELL=/usr/bin/true，让留住终端的 exec 立刻结束。
/// 预期：stdout 含官方安装命令；stderr 不含 command not found；退出码 0。
#[test]
fn antigravity_missing_cli_prints_install_hint_in_real_shell() {
    let cmd = agent_command(AgentProfile::Antigravity, None);
    let output = std::process::Command::new("/bin/zsh")
        .args(["-c", &cmd.args[1]])
        .env("PATH", "/usr/bin:/bin")
        .env("SHELL", "/usr/bin/true")
        .output()
        .expect("应能运行 zsh");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stdout.contains("curl -fsSL https://antigravity.google/cli/install.sh | bash"),
        "应展示官方安装命令: {stdout}"
    );
    assert!(
        !stderr.contains("command not found"),
        "缺命令时不应把 zsh 报错直接抛给用户: {stderr}"
    );
    assert!(output.status.success(), "安装提示脚本应成功退出");
}
