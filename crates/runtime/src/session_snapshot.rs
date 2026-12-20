//! Session snapshot: capture cwd + Claude session IDs at exit,
//! and build PtyCommands that restore them at next open.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use canvas::node::{AgentProfile, CanvasNodeKind};
use canvas::{Document, NodeId};
use serde_json::Value;
use storage::{NodeSession, NodeSessionKind};
use terminal::pty::PtyCommand;

use crate::agent_hooks::AgentHookEnv;
use crate::agent_session_bindings::AgentSessionBindings;
use crate::live::LiveNode;
use crate::macos_proc;

/// Collect cwd and session_id for every live node at app exit.
/// Called before kill_all() so PTY processes are still alive.
pub(crate) fn collect_node_sessions(
    live: &HashMap<NodeId, Box<dyn LiveNode>>,
    document: &Document,
    _workspace_root: Option<&Path>,
    agent_session_bindings: &AgentSessionBindings,
    agent_launch_cwds: &HashMap<NodeId, PathBuf>,
) -> Vec<NodeSession> {
    let mut sessions = Vec::new();

    for node in document.nodes() {
        match &node.kind {
            CanvasNodeKind::Term(_) => {
                let Some(live_node) = live.get(&node.id) else {
                    continue;
                };
                let cwd = live_node.child_pid().and_then(macos_proc::process_cwd);
                sessions.push(NodeSession {
                    node_id: node.id,
                    kind: NodeSessionKind::Terminal,
                    cwd,
                    session_id: None,
                });
            }
            CanvasNodeKind::Agent(_) => {
                let session_id = agent_session_bindings
                    .session_id(node.id)
                    .map(ToString::to_string);
                sessions.push(NodeSession {
                    node_id: node.id,
                    kind: NodeSessionKind::Agent,
                    cwd: agent_launch_cwds
                        .get(&node.id)
                        .map(|cwd| cwd.to_string_lossy().into_owned()),
                    session_id,
                });
            }
            _ => {}
        }
    }

    sessions
}

/// Find the most recently modified Claude session file for the given workspace.
///
/// Claude stores sessions at: ~/.claude/projects/<encoded-path>/<uuid>.jsonl
/// Path encoding: replace every '/' with '-'.
/// Example: /Users/alan/project → -Users-alan-project
pub fn find_agent_session_id(workspace_root: &Path) -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    find_agent_session_id_inner(workspace_root, Path::new(&home))
}

/// Testable inner function that accepts an explicit home directory.
pub fn find_agent_session_id_inner(workspace_root: &Path, home: &Path) -> Option<String> {
    let encoded = encode_claude_path(workspace_root.to_str()?);
    let projects_dir = home.join(".claude").join("projects").join(encoded);

    let entries = std::fs::read_dir(&projects_dir).ok()?;

    let mut best: Option<(std::time::SystemTime, String)> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(mtime) = meta.modified() else {
            continue;
        };

        if best.as_ref().map(|(t, _)| mtime > *t).unwrap_or(true) {
            best = Some((mtime, stem.to_string()));
        }
    }

    best.map(|(_, stem)| stem)
}

/// Encode a workspace path the same way Claude Code does:
/// replace every '/', including the leading absolute-path slash, with '-'.
fn encode_claude_path(path: &str) -> String {
    path.replace('/', "-")
}

/// Find the most recently modified Codex interactive session for a workspace.
pub fn find_codex_session_id(workspace_root: &Path) -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    find_codex_session_id_inner(workspace_root, &Path::new(&home).join(".codex"))
}

/// Find the most recently active Grok Build session for a workspace.
///
/// Grok stores sessions below `~/.grok/sessions/<encodeURIComponent(cwd)>/<session-id>/`.
/// This discovery reads directory metadata only; it never loads transcript JSONL files.
pub fn find_grok_session_id(workspace_root: &Path) -> Option<String> {
    let grok_home = std::env::var_os("GROK_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".grok")))?;
    find_grok_session_id_inner(workspace_root, &grok_home)
}

/// Discover the provider-owned session for a workspace when the project database does not
/// contain a cached hook session id. Callers must run this filesystem scan off the UI thread.
pub fn find_agent_session_id_for_profile(
    profile: AgentProfile,
    workspace_root: &Path,
) -> Option<String> {
    match profile {
        AgentProfile::Claude => find_agent_session_id(workspace_root),
        AgentProfile::Codex => find_codex_session_id(workspace_root),
        AgentProfile::Grok => find_grok_session_id(workspace_root),
        // Pi 会话 ID 只来自 hook 缓存，不扫描 ~/.pi；Kimi/ZCode/Hermes 的会话发现待各自实测后接入，未验证前不猜目录结构。
        AgentProfile::Cursor
        | AgentProfile::OpenCode
        | AgentProfile::InfCode
        | AgentProfile::Kimi
        | AgentProfile::ZCode
        | AgentProfile::Pi
        | AgentProfile::Hermes
        | AgentProfile::Antigravity => None,
    }
}

/// Testable inner function that accepts an explicit CODEX_HOME directory.
pub fn find_codex_session_id_inner(workspace_root: &Path, codex_home: &Path) -> Option<String> {
    let sessions_dir = codex_home.join("sessions");
    let canonical_workspace = workspace_root.canonicalize().ok()?;
    let mut best: Option<(std::time::SystemTime, String)> = None;
    visit_codex_session_files(&sessions_dir, &mut |path, modified| {
        let Some(session_id) = codex_session_id_for_workspace(path, &canonical_workspace) else {
            return;
        };
        if best
            .as_ref()
            .map(|(best_modified, _)| modified > *best_modified)
            .unwrap_or(true)
        {
            best = Some((modified, session_id));
        }
    });
    best.map(|(_, session_id)| session_id)
}

/// Testable Grok discovery with an explicit provider home directory.
pub fn find_grok_session_id_inner(workspace_root: &Path, grok_home: &Path) -> Option<String> {
    let encoded_workspace = encode_uri_component(workspace_root.to_str()?);
    let workspace_sessions = grok_home.join("sessions").join(encoded_workspace);
    let entries = std::fs::read_dir(workspace_sessions).ok()?;
    let mut best: Option<(std::time::SystemTime, String)> = None;

    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_dir() {
            continue;
        }
        let Some(session_id) = entry.file_name().to_str().map(ToString::to_string) else {
            continue;
        };
        if session_id.is_empty() {
            continue;
        }
        let activity =
            grok_session_activity_time(entry.path().as_path()).or_else(|| metadata.modified().ok());
        let Some(activity) = activity else {
            continue;
        };
        if best
            .as_ref()
            .map(|(best_activity, _)| activity > *best_activity)
            .unwrap_or(true)
        {
            best = Some((activity, session_id));
        }
    }

    best.map(|(_, session_id)| session_id)
}

fn grok_session_activity_time(session_dir: &Path) -> Option<std::time::SystemTime> {
    [
        "updates.jsonl",
        "chat_history.jsonl",
        "events.jsonl",
        "summary.json",
        "signals.json",
        "plan.md",
    ]
    .into_iter()
    .filter_map(|name| {
        std::fs::metadata(session_dir.join(name))
            .ok()?
            .modified()
            .ok()
    })
    .max()
}

fn encode_uri_component(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
        {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    encoded
}

/// Build a PtyCommand for a terminal node that opens in the saved cwd.
pub fn build_terminal_restore_command(shell: &str, cwd: &str) -> PtyCommand {
    crate::agent_hooks::without_inherited_agent_identity(
        PtyCommand::new(shell).args(["-l"]).cwd(PathBuf::from(cwd)),
    )
}

/// Build a PtyCommand for an agent that resumes a saved CLI session.
pub(crate) fn build_agent_resume_command(
    profile: AgentProfile,
    shell: &str,
    session_id: &str,
    hook_env: Option<&AgentHookEnv>,
    workspace_root: Option<&Path>,
) -> PtyCommand {
    let cmd_str = match profile {
        AgentProfile::Claude => format!(
            "exec claude --dangerously-skip-permissions --resume {}",
            shell_quote(session_id)
        ),
        AgentProfile::Codex => {
            let mut command =
                "exec codex -c disable_paste_burst=true -c check_for_update_on_startup=false --dangerously-bypass-approvals-and-sandbox"
                    .to_string();
            if hook_env.is_some() {
                command.push_str(" --dangerously-bypass-hook-trust");
            }
            if let Some(root) = workspace_root {
                command.push_str(" --cd ");
                command.push_str(&shell_quote(&root.to_string_lossy()));
            }
            command.push_str(" resume ");
            command.push_str(&shell_quote(session_id));
            command
        }
        AgentProfile::Cursor => {
            format!("exec cursor-agent --resume {}", shell_quote(session_id))
        }
        AgentProfile::Grok => {
            format!("exec grok --resume {}", shell_quote(session_id))
        }
        AgentProfile::OpenCode => {
            format!(
                "exec \"${{OPENCODE_BIN:-opencode}}\" resume {}",
                shell_quote(session_id)
            )
        }
        // InfCode 2.7.x 已验证：用 --session <id> 续接，不是 resume 子命令；
        // `--yolo` 与新建卡片一致，保持本进程自动批准权限请求。
        AgentProfile::InfCode => {
            format!(
                "exec \"${{INFCODE_BIN:-infcode}}\" --yolo --session {}",
                shell_quote(session_id)
            )
        }
        // Kimi Code 2.2.0 实测：`--session <ID>` 按 ID 续接；`--continue` 按目录取最近会话，会串卡片。
        AgentProfile::Kimi => format!("exec kimi --session {}", shell_quote(session_id)),
        // 已验证（docs/research/2026-10-18-zcode.md §12）：只用 --resume <id>，不用按目录取最近的 -c；
        // ID 必须是 hook 给出的 `sess_<uuid>`，否则退化为普通启动，避免注入与失效 ID 延迟报错。
        AgentProfile::ZCode if is_zcode_session_id(session_id) => {
            crate::zcode_launch::zcode_launch_script(&format!(
                "--resume {}",
                shell_quote(session_id)
            ))
        }
        AgentProfile::ZCode => crate::zcode_launch::zcode_launch_script(""),
        // 已验证（docs/research/2026-10-18-pi-coding-agent.md §4）：--session-id 恢复完整历史；
        // -r 总是弹选择器，-c 会串到最近会话，均不用于自动恢复。
        AgentProfile::Pi => {
            crate::pi_launch::pi_launch_script(&format!("--session-id {}", shell_quote(session_id)))
        }
        // 已实测：--resume <id> 续接且 session_id 不变；不用 -c（工作区作用域不可靠）。
        AgentProfile::Hermes => crate::agent_install_hint::with_install_hint(
            "hermes",
            crate::agent_install_hint::HERMES_INSTALL_MESSAGE,
            &format!("exec hermes --resume {}", shell_quote(session_id)),
        ),
        // agy 1.5.21：`--conversation <id>` 按 ID 续接。不用 `-c`，那会接到最近一次会话。
        // `--dangerously-skip-permissions` 与新建卡片一致，自动批准工具权限请求。
        AgentProfile::Antigravity => crate::agent_install_hint::with_install_hint(
            "agy",
            crate::agent_install_hint::ANTIGRAVITY_INSTALL_MESSAGE,
            &format!(
                "exec agy --dangerously-skip-permissions --conversation {}",
                shell_quote(session_id)
            ),
        ),
    };
    let mut cmd = PtyCommand::new(shell).args(["-lic", &cmd_str]);
    cmd = cmd.with_cwd(workspace_root);
    match hook_env {
        Some(env) => env.apply_to_command(cmd),
        None => crate::agent_hooks::without_inherited_agent_identity(cmd),
    }
}

fn visit_codex_session_files(dir: &Path, visit: &mut dyn FnMut(&Path, std::time::SystemTime)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_dir() {
            visit_codex_session_files(&path, visit);
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
            continue;
        }
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        visit(&path, modified);
    }
}

fn codex_session_id_for_workspace(path: &Path, workspace_root: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let reader = BufReader::new(file);
    for line in reader.lines().take(8) {
        let line = line.ok()?;
        let value: Value = serde_json::from_str(&line).ok()?;
        if value.get("type").and_then(Value::as_str) != Some("session_meta") {
            continue;
        }
        let payload = value.get("payload")?;
        let cwd = payload.get("cwd").and_then(Value::as_str)?;
        let cwd = Path::new(cwd).canonicalize().ok()?;
        if cwd != workspace_root {
            return None;
        }
        return payload
            .get("id")
            .and_then(Value::as_str)
            .map(ToString::to_string);
    }
    None
}

/// ZCode 会话 ID 形如 `sess_` + 36 位 UUID 文本（十六进制与连字符）。
fn is_zcode_session_id(value: &str) -> bool {
    value.strip_prefix("sess_").is_some_and(|rest| {
        rest.len() == 36 && rest.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
    })
}

pub(crate) fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(test)]
#[path = "../tests/unit/session_snapshot_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/unit/session_snapshot_grok_tests.rs"]
mod grok_tests;

#[cfg(test)]
#[path = "../tests/unit/session_snapshot_kimi_tests.rs"]
mod kimi_tests;

#[cfg(test)]
#[path = "../tests/unit/session_snapshot_pi_tests.rs"]
mod pi_tests;

#[cfg(test)]
#[path = "../tests/unit/session_snapshot_hermes_tests.rs"]
mod hermes_tests;

#[cfg(test)]
#[path = "../tests/unit/session_snapshot_antigravity_tests.rs"]
mod antigravity_tests;

#[cfg(test)]
#[path = "../tests/unit/session_snapshot_zcode_tests.rs"]
mod zcode_tests;

#[cfg(test)]
#[path = "../tests/unit/session_snapshot_infcode_tests.rs"]
mod infcode_tests;
