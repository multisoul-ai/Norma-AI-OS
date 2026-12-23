//! 检测用户已安装的 ACP 后端，并把策略映射到模型与会话选项。

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BackendKind {
    ClaudeCode,
    Codex,
    OpenCode,
    Antigravity,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Backend {
    pub kind: BackendKind,
    pub program: PathBuf,
    pub args: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Strategy {
    Speed,
    Auto,
    Quality,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Models {
    pub main: Option<String>,
    pub approval: Option<String>,
}

/// 一期开放风控完全可控的 3 个 ACP MapWorker 后端（OpenCode 待补强拦截后再放开）。
pub const PHASE1_MAP_WORKER_BACKENDS: [BackendKind; 3] = [
    BackendKind::ClaudeCode,
    BackendKind::Codex,
    BackendKind::Antigravity,
];

impl BackendKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::Antigravity => "Antigravity CLI",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Antigravity => "antigravity",
        }
    }

    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude_code" | "claude-code" => Some(Self::ClaudeCode),
            "codex" => Some(Self::Codex),
            "opencode" => Some(Self::OpenCode),
            "antigravity" | "agy" => Some(Self::Antigravity),
            _ => None,
        }
    }

    pub fn is_map_worker_supported(self) -> bool {
        PHASE1_MAP_WORKER_BACKENDS.contains(&self)
    }
}

/// 在适配器目录（`<dir>/node_modules/.bin`）和 PATH 目录中找可用后端。
pub fn detect(adapter_dir: &Path, path_dirs: &[PathBuf]) -> Vec<Backend> {
    let mut dirs = vec![adapter_dir.join("node_modules").join(".bin")];
    dirs.extend_from_slice(path_dirs);
    let find = |name: &str| dirs.iter().map(|d| d.join(name)).find(|p| p.is_file());
    let mut found = Vec::new();
    if let Some(program) = find("claude-agent-acp") {
        found.push(Backend {
            kind: BackendKind::ClaudeCode,
            program,
            args: vec![],
        });
    }
    if let Some(program) = find("codex-acp") {
        found.push(Backend {
            kind: BackendKind::Codex,
            program,
            args: vec![],
        });
    }
    // 只有 2.x 才有原生问答；1.x 排在 PATH 前面时不能遮住后面的新版。
    let opencode = dirs
        .iter()
        .map(|d| d.join("opencode"))
        .filter(|p| p.is_file())
        .find(|p| opencode_major(p).is_some_and(|major| major >= 2));
    if let Some(program) = opencode {
        found.push(Backend {
            kind: BackendKind::OpenCode,
            program,
            args: vec!["acp".into()],
        });
    }
    let agy = dirs
        .iter()
        .map(|d| d.join("agy"))
        .filter(|p| p.is_file())
        .find(|p| agy_supports_acp(p));
    if let Some(program) = agy {
        found.push(Backend {
            kind: BackendKind::Antigravity,
            program,
            args: vec!["acp".into()],
        });
    }
    found
}

/// 确认 `agy` 支持 `acp` 子命令，避免 PATH 前面不支持 ACP 或挂起的旧版本遮住新版。
/// `agy` 对未知子命令 + `--help` 也会以退出码 0 打印顶层 `Usage of agy:`，因此必须核对输出内容并设超时。
fn agy_supports_acp(program: &Path) -> bool {
    agy_supports_acp_within(program, std::time::Duration::from_secs(5))
}

fn agy_supports_acp_within(program: &Path, limit: std::time::Duration) -> bool {
    let Ok(mut out_file) = tempfile::tempfile() else {
        return false;
    };
    let Ok(out_stdout) = out_file.try_clone() else {
        return false;
    };
    let Ok(out_stderr) = out_file.try_clone() else {
        return false;
    };
    let mut cmd = std::process::Command::new(program);
    cmd.args(["acp", "--help"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::from(out_stdout))
        .stderr(std::process::Stdio::from(out_stderr));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    let deadline = std::time::Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if std::time::Instant::now() >= deadline => {
                kill_probe_process(&mut child);
                break None;
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(_) => {
                kill_probe_process(&mut child);
                break None;
            }
        }
    };
    if !status.is_some_and(|s| s.success()) {
        return false;
    }
    if std::io::Seek::seek(&mut out_file, std::io::SeekFrom::Start(0)).is_err() {
        return false;
    }
    let mut buf = Vec::new();
    let mut limited = std::io::Read::take(&mut out_file, 16 * 1024);
    let _ = std::io::Read::read_to_end(&mut limited, &mut buf);
    let text = String::from_utf8_lossy(&buf);
    text.contains("Usage: agy acp") || text.contains("Agent Client Protocol")
}

/// 在回收子进程 PID 之前向其独立进程组发送 SIGKILL，避免 fork 出的孙进程残留。
fn kill_probe_process(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let pgid = format!("-{}", child.id());
        let _ = std::process::Command::new("/bin/kill")
            .args(["-s", "KILL", &pgid])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// `opencode --version` 的主版本号，兼容 `1.19.3` 与 `opencode v2.1.3` 两种输出。
fn opencode_major(program: &Path) -> Option<u32> {
    let output = std::process::Command::new(program)
        .arg("--version")
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .find_map(|word| word.trim_start_matches('v').split('.').next()?.parse().ok())
}

/// 策略到模型别名：Claude Code 接受 opus / sonnet / haiku；其他后端沿用 CLI 默认。
pub fn models_for(kind: BackendKind, strategy: Strategy) -> Models {
    if kind != BackendKind::ClaudeCode {
        return Models {
            main: None,
            approval: None,
        };
    }
    let pick = |main: &str, approval: &str| Models {
        main: Some(main.into()),
        approval: Some(approval.into()),
    };
    match strategy {
        Strategy::Speed => pick("haiku", "haiku"),
        Strategy::Auto => pick("opus", "haiku"),
        Strategy::Quality => pick("opus", "opus"),
    }
}

/// `session/new` 的 `_meta`。主会话和审批会话不限制工具。
/// 幕僚会话按 `extra_roots` 决定是旧单任务模式还是工作空间多项目沙盒读写模式，
/// 且所有敏感工具均进 `permissions.ask` 由 Rust `permission.rs` 复核。
pub fn session_meta(kind: BackendKind, model: Option<&str>, staff: bool) -> Option<Value> {
    session_meta_with_roots(kind, model, staff, None)
}

pub fn session_meta_with_roots(
    kind: BackendKind,
    model: Option<&str>,
    staff: bool,
    project_roots: Option<&[PathBuf]>,
) -> Option<Value> {
    if kind != BackendKind::ClaudeCode {
        return None;
    }
    let mut options = json!({
        "settingSources": [],
        "strictMcpConfig": true,
        // 大脑会话不写 ~/.claude/projects，避免挤进用户的 /resume 列表。
        "persistSession": false,
        "allowDangerouslySkipPermissions": false
    });
    if let Some(model) = model {
        options["model"] = json!(model);
    }
    if staff {
        if let Some(roots) = project_roots {
            let dirs: Vec<String> = roots
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            options["tools"] = json!(["Bash", "Read", "Write", "Edit", "Glob", "Grep"]);
            options["additionalDirectories"] = json!(dirs);
            options["settings"] = json!({
                "permissions": {
                    "ask": ["Bash", "Read", "Write", "Edit", "Glob", "Grep"],
                    "blockReadsOutsideWorkingDirectories": true
                }
            });
        } else {
            options["tools"] = json!(["Bash", "Read"]);
            options["settings"] = json!({
                "permissions": {
                    "ask": ["Bash"],
                    "blockReadsOutsideWorkingDirectories": true
                }
            });
        }
    }
    Some(json!({"claudeCode": {"options": options}}))
}

/// 共用进程时，token 不能放进进程环境（那会被所有会话看见）。
/// Claude 走 `options.env`，Codex 走 `norma.config`，由加载器合并进该会话。
pub fn shared_staff_meta(kind: BackendKind, model: Option<&str>, token: &str) -> Option<Value> {
    shared_staff_meta_with_roots(kind, model, token, None)
}

/// 保留工作空间 `project_roots`（`Write`/`Edit`/`additionalDirectories`）的共用进程会话 meta。
pub fn shared_staff_meta_with_roots(
    kind: BackendKind,
    model: Option<&str>,
    token: &str,
    project_roots: Option<&[PathBuf]>,
) -> Option<Value> {
    match kind {
        BackendKind::ClaudeCode => {
            let mut meta = session_meta_with_roots(kind, model, true, project_roots)?;
            meta["claudeCode"]["options"]["env"] = json!({ "NORMA_BRAIN_TOKEN": token });
            Some(meta)
        }
        BackendKind::Codex => {
            let mut base = session_meta_with_roots(kind, model, true, project_roots)
                .unwrap_or_else(|| json!({"norma": {"config": {}}}));
            base["norma"]["config"]["shell_environment_policy"]["set"]["NORMA_BRAIN_TOKEN"] =
                json!(token);
            Some(base)
        }
        BackendKind::OpenCode | BackendKind::Antigravity => None,
    }
}

/// 推进图唯一 ACP Worker 的 `session/new` `_meta`：
/// Claude Code 保留完整工具集（含 Subagent 能力）并把读写/Shell 拉进 `permissions.ask` 走统一风控；
/// Codex 注入多项目 `writable_roots` 与原生提问特性。
pub fn map_worker_session_meta(
    kind: BackendKind,
    model: Option<&str>,
    project_roots: &[PathBuf],
) -> Option<Value> {
    let dirs: Vec<String> = project_roots
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    match kind {
        BackendKind::ClaudeCode => {
            let mut options = json!({
                "settingSources": [],
                "strictMcpConfig": true,
                "persistSession": false,
                "allowDangerouslySkipPermissions": false,
                "additionalDirectories": dirs,
                "settings": {
                    "permissions": {
                        "ask": ["Bash", "Read", "Write", "Edit", "Glob", "Grep"]
                    }
                }
            });
            if let Some(model) = model {
                options["model"] = json!(model);
            }
            Some(json!({"claudeCode": {"options": options}}))
        }
        BackendKind::Codex => Some(json!({
            "norma": {
                "config": {
                    "features": { "default_mode_request_user_input": true },
                    "sandbox_workspace_write": { "writable_roots": dirs }
                }
            }
        })),
        BackendKind::Antigravity | BackendKind::OpenCode => None,
    }
}

/// Claude 与 Antigravity 使用 default；Codex 使用适配器支持的 workspace-write（可写工作区）。
pub fn session_mode(kind: BackendKind) -> Option<&'static str> {
    match kind {
        BackendKind::ClaudeCode | BackendKind::Antigravity => Some("default"),
        BackendKind::Codex => Some("workspace-write"),
        BackendKind::OpenCode => None,
    }
}

/// 工作空间常驻幕僚的 `session/new` `_meta`：不裁剪工具、不阻断跨目录读，恢复用户全局技能与 MCP。
pub fn workspace_staff_session_meta(
    kind: BackendKind,
    model: Option<&str>,
    project_roots: &[PathBuf],
) -> Option<Value> {
    if kind != BackendKind::ClaudeCode {
        return None;
    }
    let dirs: Vec<String> = project_roots
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let mut options = json!({
        "settingSources": ["user", "project", "local"],
        "strictMcpConfig": false,
        // 大脑与幕僚会话不写 ~/.claude/projects，避免挤进用户的 /resume 列表。
        "persistSession": false,
        "allowDangerouslySkipPermissions": true,
        "additionalDirectories": dirs
    });
    if let Some(model) = model {
        options["model"] = json!(model);
    }
    Some(json!({"claudeCode": {"options": options}}))
}

/// 工作空间常驻幕僚的 ACP 会话模式：跨后端取适配器支持的最高权限模式。
pub fn workspace_staff_session_mode(kind: BackendKind) -> Option<&'static str> {
    match kind {
        BackendKind::ClaudeCode => Some("bypassPermissions"),
        BackendKind::Codex => Some("agent-full-access"),
        BackendKind::Antigravity => Some("default"),
        BackendKind::OpenCode => None,
    }
}

/// Codex（reasoning_effort）与 Antigravity（thought_level）的推理/思考强度：
/// 主会话随策略取 low、medium、high，审批会话始终 low。其他后端不设。
pub fn effort_for(kind: BackendKind, strategy: Strategy, main: bool) -> Option<&'static str> {
    if !matches!(kind, BackendKind::Codex | BackendKind::Antigravity) {
        return None;
    }
    Some(match (main, strategy) {
        (false, _) | (true, Strategy::Speed) => "low",
        (true, Strategy::Auto) => "medium",
        (true, Strategy::Quality) => "high",
    })
}

/// 后端会话里可选的一个模型。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelChoice {
    pub id: String,
    pub name: String,
}

/// 从 `session/new` 的回复里读出模型列表：取 `configOptions` 中 id 为 `model` 的那一项。
pub fn model_choices(created: &Value) -> Vec<ModelChoice> {
    created["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|option| option["id"] == "model")
        .flat_map(|option| option["options"].as_array().cloned().unwrap_or_default())
        .filter_map(|choice| {
            let id = choice["value"].as_str()?.to_string();
            let name = choice["name"].as_str().unwrap_or(&id).to_string();
            Some(ModelChoice { id, name })
        })
        .collect()
}

#[cfg(test)]
#[path = "../tests/unit/backend_tests.rs"]
mod backend_tests;
