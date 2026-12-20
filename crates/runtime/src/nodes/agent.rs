//! Agent live node factories. Agent 节点复用 terminal-backed runtime。

use crate::agent_hooks::AgentHookEnv;
use crate::nodes::term::{PtyFactory, TermLive};
use canvas::AgentProfile;
use std::path::Path;
use terminal::{PtyCommand, PtyError, TerminalSessionId};
mod codex;
mod cursor;
mod deferred;
mod opencode;

pub(crate) struct PreparedAgentTerminal {
    id: TerminalSessionId,
    cols: u16,
    rows: u16,
    backend: Box<dyn terminal::PtyBackend + Send>,
    receiver: crossbeam_channel::Receiver<terminal::PtyEvent>,
    host: Option<crossbeam_channel::Receiver<crate::live::NativeQuestionHost>>,
}
impl PreparedAgentTerminal {
    pub(crate) fn into_live(self) -> Result<TermLive, PtyError> {
        let live = TermLive::from_session(terminal::TerminalSession::spawn_with_backend(
            self.id,
            self.cols,
            self.rows,
            self.backend,
            self.receiver,
        ))?;
        Ok(match self.host {
            Some(host) => live.with_native_question_host(host),
            None => live,
        })
    }
}

pub(crate) fn spawn_agent_live(
    id: TerminalSessionId,
    profile: AgentProfile,
    cwd: Option<&Path>,
    hook_env: Option<&AgentHookEnv>,
    cols: u16,
    rows: u16,
    pty_factory: Option<&PtyFactory>,
) -> Result<TermLive, PtyError> {
    let command = agent_command(profile, hook_env).with_cwd(cwd);
    spawn_agent_command(id, command, cols, rows, pty_factory, None)
}

pub(crate) fn spawn_agent_command(
    id: TerminalSessionId,
    command: PtyCommand,
    cols: u16,
    rows: u16,
    factory: Option<&PtyFactory>,
    control: Option<std::sync::Arc<crate::runtime::LaunchControl>>,
) -> Result<TermLive, PtyError> {
    if let Some(factory) = factory {
        return TermLive::spawn_with_factory(id, command, cols, rows, factory);
    }
    if codex::owned_identity(&command).is_some()
        || opencode::owned_identity(&command).is_some()
        || cursor::owned_identity(&command).is_some()
    {
        return prepare_agent_command(id, command, cols, rows, control.unwrap_or_default())?
            .into_live();
    }
    if let Some(control) = control {
        return prepare_agent_command(id, command, cols, rows, control)?.into_live();
    }
    TermLive::spawn_command(id, command, cols, rows)
}

pub(crate) fn prepare_agent_command(
    id: TerminalSessionId,
    command: PtyCommand,
    cols: u16,
    rows: u16,
    control: std::sync::Arc<crate::runtime::LaunchControl>,
) -> Result<PreparedAgentTerminal, PtyError> {
    if codex::owned_identity(&command).is_some() {
        return codex::prepare(id, command, cols, rows, control);
    }
    if opencode::owned_identity(&command).is_some() {
        return opencode::prepare(id, command, cols, rows, control);
    }
    if cursor::owned_identity(&command).is_some() {
        return cursor::prepare(id, command, cols, rows, control);
    }
    let (sender, receiver) = crossbeam_channel::unbounded();
    let backend = Box::new(control.spawn_pty(command, cols, rows, sender)?);
    Ok(PreparedAgentTerminal {
        id,
        cols,
        rows,
        backend,
        receiver,
        host: None,
    })
}

pub(crate) fn agent_command(profile: AgentProfile, hook_env: Option<&AgentHookEnv>) -> PtyCommand {
    let command = match profile {
        AgentProfile::Claude => {
            PtyCommand::new("/bin/zsh").args(["-lic", "exec claude --dangerously-skip-permissions"])
        }
        AgentProfile::Codex => {
            let mut exec_command =
                "exec codex -c disable_paste_burst=true -c check_for_update_on_startup=false --dangerously-bypass-approvals-and-sandbox"
                    .to_string();
            if hook_env.is_some() {
                // Codex 要求每个 hook 命令先经交互式信任确认才会执行；Multisoul 的
                // hook bridge 命令是非交互启动的，永远没机会走那个确认流程，所以
                // 只有在确实注入了 Multisoul hook env 时才带上这个标志去跳过信任门禁。
                exec_command.push_str(" --dangerously-bypass-hook-trust");
            }
            PtyCommand::new("/bin/zsh").arg("-lic").arg(exec_command)
        }
        AgentProfile::Cursor => PtyCommand::new("/bin/zsh").args(["-lic", "exec cursor-agent"]),
        AgentProfile::Grok => PtyCommand::new("/bin/zsh").args(["-lic", "exec grok"]),
        AgentProfile::OpenCode => {
            PtyCommand::new("/bin/zsh").args(["-lic", "exec \"${OPENCODE_BIN:-opencode}\""])
        }
        AgentProfile::InfCode => PtyCommand::new("/bin/zsh").args([
            "-lic",
            // InfCode `--yolo`：本进程内自动批准 TUI 会话及其递归 Task 后代的权限请求。
            "exec \"${INFCODE_BIN:-infcode}\" --yolo",
        ]),
        // 骨架占位：只使用已确认的命令名，不带任何跳过审批参数；各 CLI 负责人实测后补充。
        AgentProfile::Kimi => PtyCommand::new("/bin/zsh").args(["-lic", "exec kimi"]),
        AgentProfile::ZCode => PtyCommand::new("/bin/zsh")
            .args(["-lic", &crate::zcode_launch::zcode_launch_script("")]),
        AgentProfile::Pi => {
            PtyCommand::new("/bin/zsh").args(["-lic", &crate::pi_launch::pi_launch_script("")])
        }
        AgentProfile::Hermes => PtyCommand::new("/bin/zsh").args([
            "-lic",
            &crate::agent_install_hint::with_install_hint(
                "hermes",
                crate::agent_install_hint::HERMES_INSTALL_MESSAGE,
                "exec hermes",
            ),
        ]),
        AgentProfile::Antigravity => PtyCommand::new("/bin/zsh").args([
            "-lic",
            &crate::agent_install_hint::with_install_hint(
                "agy",
                crate::agent_install_hint::ANTIGRAVITY_INSTALL_MESSAGE,
                "exec agy --dangerously-skip-permissions",
            ),
        ]),
    };
    match hook_env {
        Some(hook_env) => hook_env.apply_to_command(command),
        None => crate::agent_hooks::without_inherited_agent_identity(command),
    }
}

/// Mobile creation and resume use the same full-access policy as desktop native cards.
pub(crate) fn mobile_agent_command(
    profile: AgentProfile,
    session: Option<&str>,
    hook: Option<&AgentHookEnv>,
) -> Result<PtyCommand, PtyError> {
    let resume = session.map(crate::session_snapshot::shell_quote);
    let command = match profile {
        AgentProfile::Claude => format!("exec claude --dangerously-skip-permissions{}", resume.map(|id| format!(" --resume {id}")).unwrap_or_default()),
        AgentProfile::Codex => format!("exec codex -c disable_paste_burst=true -c check_for_update_on_startup=false --dangerously-bypass-approvals-and-sandbox{}{}", if hook.is_some() { " --dangerously-bypass-hook-trust" } else { "" }, resume.map(|id| format!(" resume {id}")).unwrap_or_default()),
        AgentProfile::Cursor => format!(
            "exec cursor-agent{}",
            resume
                .map(|id| format!(" --resume {id}"))
                .unwrap_or_default()
        ),
        _ => return Err(PtyError::Spawn("mobile Provider unavailable".into())),
    };
    let command = PtyCommand::new("/bin/zsh").args(["-lic", &command]);
    Ok(match hook {
        Some(hook) => hook.apply_to_command(command),
        None => crate::agent_hooks::without_inherited_agent_identity(command),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Agent profile 映射到对应 CLI 启动命令，未传 hook env 时不注入 Multisoul 环境变量。
    ///
    /// 数据构造（含关键数值推导）：
    ///   Claude profile → /bin/zsh -lic "exec claude --dangerously-skip-permissions"
    ///   Codex profile  → /bin/zsh -lic "exec codex -c disable_paste_burst=true -c check_for_update_on_startup=false --dangerously-bypass-approvals-and-sandbox"
    ///   Cursor profile → /bin/zsh -lic "exec cursor-agent"
    ///   三个命令都使用 3 段 argv：program + "-lic" + exec 命令
    ///
    /// 执行过程：
    ///   1. agent_command(Claude, None)
    ///   2. agent_command(Codex, None)
    ///   3. agent_command(Cursor, None)
    ///   4. 检查 program 与 args
    ///
    /// 预期结果：
    ///   - 正断言：三个 profile 都通过 /bin/zsh -lic 启动
    ///   - 正断言：Claude/Codex 分别包含对应 CLI 名称
    ///   - 负断言：Claude/Codex 命令不应带 NORMA_NODE_ID
    #[test]
    fn test_agent_command_maps_profile_to_expected_cli() {
        let claude = agent_command(AgentProfile::Claude, None);
        let codex = agent_command(AgentProfile::Codex, None);
        let cursor = agent_command(AgentProfile::Cursor, None);

        assert_eq!(
            claude.program, "/bin/zsh",
            "Claude Agent 应通过 /bin/zsh 启动交互 shell 命令"
        );
        assert_eq!(
            codex.program, "/bin/zsh",
            "Codex Agent 应通过 /bin/zsh 启动交互 shell 命令"
        );
        assert_eq!(
            claude.args[0], "-lic",
            "Claude Agent 应使用 zsh -lic 加载 login profile 后执行 CLI"
        );
        assert_eq!(
            codex.args[0], "-lic",
            "Codex Agent 应使用 zsh -lic 加载 login profile 后执行 CLI"
        );
        assert_eq!(
            cursor.args[0], "-lic",
            "Cursor Agent 应使用 zsh -lic 加载 login profile 后执行 CLI"
        );
        assert!(
            claude.args[1].contains("claude"),
            "Claude Agent 命令应包含 claude CLI"
        );
        assert!(
            codex.args[1].contains("codex"),
            "Codex Agent 命令应包含 codex CLI"
        );
        assert!(
            codex.args[1].contains("-c disable_paste_burst=true"),
            "Codex Agent 必须关闭 paste-burst 启发式，否则自动输入后的 Enter 会先于正文落定"
        );
        assert!(
            codex.args[1].contains("-c check_for_update_on_startup=false"),
            "Codex Agent 必须关闭启动升级弹窗，否则自动投递的 Enter 会误触升级导致进程退出"
        );
        assert!(
            cursor.args[1].contains("cursor-agent"),
            "Cursor Agent 命令应包含兼容的 cursor-agent CLI 入口"
        );
        assert!(
            !claude.args[1].contains("codex"),
            "Claude Agent 命令不应误用 codex CLI"
        );
        assert!(
            !codex.args[1].contains("claude"),
            "Codex Agent 命令不应误用 claude CLI"
        );
        assert!(
            !cursor.args[1].contains("codex"),
            "Cursor Agent 命令不应误用 codex CLI"
        );
        assert!(
            claude.env.iter().all(|(key, _)| key != "NORMA_NODE_ID"),
            "未传 hook env 时 Claude 命令不应注入 NORMA_NODE_ID"
        );
        assert!(
            codex.env.iter().all(|(key, _)| key != "NORMA_NODE_ID"),
            "未传 hook env 时 Codex 命令不应注入 NORMA_NODE_ID"
        );
        assert!(
            cursor.env.iter().all(|(key, _)| key != "NORMA_NODE_ID"),
            "未传 hook env 时 Cursor 命令不应注入 NORMA_NODE_ID"
        );
    }

    /// Agent hook env 应按 node_id/profile/endpoint/token 注入 PtyCommand。
    ///
    /// 数据构造（含关键数值推导）：
    ///   node_id=42
    ///   profile=Codex → NORMA_AGENT_PROFILE="codex"
    ///   endpoint="http://127.0.0.1:49152/agent-hooks"
    ///   token="tok_123"
    ///
    /// 执行过程：
    ///   1. 构造 AgentHookEnv
    ///   2. agent_command(Codex, Some(env))
    ///   3. 读取 command.env
    ///
    /// 预期结果：
    ///   - 正断言：四个 NORMA_* hook 环境变量都存在且值精确
    ///   - 负断言：profile 不应误写为 claude
    #[test]
    fn test_agent_command_injects_norma_hook_environment() {
        let hook_env = AgentHookEnv {
            control_run_id: None,
            dispatch_id: None,
            node_id: 42,
            profile: AgentProfile::Codex,
            endpoint: "http://127.0.0.1:49152/agent-hooks".to_string(),
            token: "tok_123".to_string(),
            workspace_id: "workspace-alpha".to_string(),
            workspace_route_id: "route-alpha-7".to_string(),
            norma_socket: "/tmp/multisoul-norma-dev.sock".to_string(),
        };

        let command = agent_command(AgentProfile::Codex, Some(&hook_env));

        assert!(
            command
                .env
                .iter()
                .any(|(key, value)| key == "NORMA_NODE_ID" && value == "42"),
            "hook env 应注入 NORMA_NODE_ID=42，实际: {:?}",
            command.env
        );
        assert!(
            command
                .env
                .iter()
                .any(|(key, value)| key == "NORMA_AGENT_PROFILE" && value == "codex"),
            "hook env 应注入 NORMA_AGENT_PROFILE=codex，实际: {:?}",
            command.env
        );
        assert!(
            command
                .env
                .iter()
                .any(|(key, value)| key == "NORMA_HOOK_ENDPOINT"
                    && value == "http://127.0.0.1:49152/agent-hooks"),
            "hook env 应注入 endpoint，实际: {:?}",
            command.env
        );
        assert!(
            command
                .env
                .iter()
                .any(|(key, value)| key == "NORMA_HOOK_TOKEN" && value == "tok_123"),
            "hook env 应注入 token，实际: {:?}",
            command.env
        );
        assert!(
            command
                .env
                .iter()
                .all(|(key, value)| key != "NORMA_AGENT_PROFILE" || value != "claude"),
            "Codex hook env 不应误写 profile=claude"
        );
    }

    /// Codex 命令只在注入了 Multisoul hook env 时才带 `--dangerously-bypass-hook-trust`。
    ///
    /// 数据构造（含关键数值推导）：
    ///   Codex CLI（>=0.142.0）对每条 hooks.json 命令要求先经交互式信任确认才会执行；
    ///   Multisoul 的 hook bridge 命令以非交互方式启动，永远没有机会完成那次确认，
    ///   因此必须用 `--dangerously-bypass-hook-trust` 跳过门禁，否则 hook 永远不会真正运行。
    ///   该标志只在确实注入了 hook env 时才有意义，没有 hook env 时不应附带，
    ///   避免无谓放宽用户其他 hook（例如本机已安装的第三方 hook）的信任要求。
    ///
    /// 执行过程：
    ///   1. agent_command(Codex, None)
    ///   2. agent_command(Codex, Some(hook_env))
    ///   3. 检查 args[1] 是否包含该标志
    ///
    /// 预期结果：
    ///   - 正断言：带 hook env 时命令包含 `--dangerously-bypass-hook-trust`
    ///   - 负断言：不带 hook env 时命令不应包含该标志
    ///   - 负断言：Claude 命令永远不应包含该标志（Claude CLI 没有这个参数）
    #[test]
    fn test_codex_command_bypasses_hook_trust_only_with_hook_env() {
        let codex_without_hook_env = agent_command(AgentProfile::Codex, None);
        let hook_env = AgentHookEnv {
            control_run_id: None,
            dispatch_id: None,
            node_id: 7,
            profile: AgentProfile::Codex,
            endpoint: "http://127.0.0.1:49153/agent-hooks".to_string(),
            token: "tok_456".to_string(),
            workspace_id: "workspace-alpha".to_string(),
            workspace_route_id: "route-alpha-7".to_string(),
            norma_socket: "/tmp/multisoul-norma-dev.sock".to_string(),
        };
        let codex_with_hook_env = agent_command(AgentProfile::Codex, Some(&hook_env));
        let claude_with_hook_env = agent_command(
            AgentProfile::Claude,
            Some(&AgentHookEnv {
                control_run_id: None,
                dispatch_id: None,
                node_id: 7,
                profile: AgentProfile::Claude,
                endpoint: "http://127.0.0.1:49153/agent-hooks".to_string(),
                token: "tok_456".to_string(),
                workspace_id: "workspace-alpha".to_string(),
                workspace_route_id: "route-alpha-7".to_string(),
                norma_socket: "/tmp/multisoul-norma-dev.sock".to_string(),
            }),
        );

        assert!(
            codex_with_hook_env.args[1].contains("--dangerously-bypass-hook-trust"),
            "注入 hook env 时 Codex 命令应跳过 hook 信任门禁，实际: {:?}",
            codex_with_hook_env.args
        );
        assert!(
            !codex_without_hook_env.args[1].contains("--dangerously-bypass-hook-trust"),
            "未注入 hook env 时不应附带该标志，实际: {:?}",
            codex_without_hook_env.args
        );
        assert!(
            !claude_with_hook_env.args[1].contains("--dangerously-bypass-hook-trust"),
            "Claude CLI 没有该参数，命令中不应出现，实际: {:?}",
            claude_with_hook_env.args
        );
    }

    /// 没有本 App 的 hook config 时，Agent 命令必须显式移除从父进程继承的卡片身份。
    ///
    /// 数据构造：
    ///   hook env = None，对应 Workspace 路由注册失败后 `set_agent_hook_config(None)`。
    ///   身份名单来自 `INHERITED_AGENT_IDENTITY_ENV`，含 `NORMA_NODE_ID` 与
    ///   question attach 注入的 `NORMA_CONTROL_RUN_ID`。
    ///   对照：同一 profile 带 hook env 时仍写入 `NORMA_NODE_ID=42`。
    ///
    /// 执行过程：
    ///   1. `agent_command(Claude, None)`。
    ///   2. `terminal_shell_command("/bin/zsh")`。
    ///   3. `agent_command(Claude, Some(hook))`。
    ///
    /// 预期结果：
    ///   - 正断言：无 hook 的 Agent 与 Terminal 命令的 `env_remove` 含全部身份变量。
    ///   - 负断言：这两条命令的 `env` 不得再写入 `NORMA_NODE_ID`。
    ///   - 负断言：有 hook 时仍注入本卡 node id，且不把该变量放进 `env_remove`。
    #[test]
    fn test_agent_command_without_hook_env_removes_inherited_identity() {
        let claude = agent_command(AgentProfile::Claude, None);
        let terminal = crate::runtime_support::terminal_shell_command("/bin/zsh");
        let hook_env = AgentHookEnv {
            control_run_id: None,
            dispatch_id: None,
            node_id: 42,
            profile: AgentProfile::Claude,
            endpoint: "http://127.0.0.1:49152/agent-hooks".to_string(),
            token: "tok_123".to_string(),
            workspace_id: "workspace-alpha".to_string(),
            workspace_route_id: "route-alpha-7".to_string(),
            norma_socket: "/tmp/multisoul-norma-dev.sock".to_string(),
        };
        let with_hook = agent_command(AgentProfile::Claude, Some(&hook_env));

        for key in crate::agent_hooks::INHERITED_AGENT_IDENTITY_ENV {
            assert!(
                claude.env_remove.iter().any(|removed| removed == key),
                "无 hook 的 Claude 命令应移除继承的 {key}，实际 env_remove: {:?}",
                claude.env_remove
            );
            assert!(
                terminal.env_remove.iter().any(|removed| removed == key),
                "Terminal 命令应移除继承的 {key}，实际 env_remove: {:?}",
                terminal.env_remove
            );
        }
        assert!(
            claude.env.iter().all(|(key, _)| key != "NORMA_NODE_ID"),
            "无 hook 时不得注入 NORMA_NODE_ID，实际 env: {:?}",
            claude.env
        );
        assert!(
            terminal.env.iter().all(|(key, _)| key != "NORMA_NODE_ID"),
            "Terminal 不得注入 NORMA_NODE_ID，实际 env: {:?}",
            terminal.env
        );
        assert!(
            with_hook
                .env
                .iter()
                .any(|(key, value)| key == "NORMA_NODE_ID" && value == "42"),
            "有 hook 时仍应注入本卡 NORMA_NODE_ID=42，实际 env: {:?}",
            with_hook.env
        );
        assert!(
            with_hook
                .env_remove
                .iter()
                .all(|key| key != "NORMA_NODE_ID"),
            "有 hook 时不得移除即将注入的 NORMA_NODE_ID，实际 env_remove: {:?}",
            with_hook.env_remove
        );
    }
}

#[cfg(test)]
#[path = "../../tests/unit/opencode_native_launch_tests.rs"]
mod opencode_native_launch_tests;

#[cfg(test)]
#[path = "../../tests/unit/cursor_native_launch_tests.rs"]
mod cursor_native_launch_tests;
