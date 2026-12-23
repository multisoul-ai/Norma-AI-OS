use super::handshake;
use crate::acp::client::SessionOptions;
use crate::acp::wire::{Incoming, Rpc};
use crate::backend::{session_mode, BackendKind};
use serde_json::{json, Value};
use std::io;
use std::sync::{atomic::AtomicBool, mpsc::RecvTimeoutError};
use std::time::Duration;

struct CodexRpc {
    sandbox: Value,
    requested_collaboration: Option<Value>,
    reject: Option<&'static str>,
    session_params: Value,
    closed: bool,
    next: Option<Incoming>,
}

impl CodexRpc {
    fn new() -> Self {
        Self {
            sandbox: json!("agent"),
            requested_collaboration: None,
            reject: None,
            session_params: Value::Null,
            closed: false,
            next: None,
        }
    }
}

impl Rpc for CodexRpc {
    fn send_request(&mut self, method: &str, params: Value) -> io::Result<u64> {
        let result = match method {
            "initialize" => Ok(json!({})),
            "session/new" => {
                self.session_params = params;
                Ok(json!({"sessionId": "staff-session"}))
            }
            "session/close" => {
                self.closed = params["sessionId"] == "staff-session";
                Ok(json!({}))
            }
            method if self.reject == Some(method) => Err(json!({"code": -32602})),
            "session/set_mode" => {
                self.sandbox = params["modeId"].clone();
                Ok(json!({}))
            }
            "session/set_config_option" if params["configId"] == "collaboration_mode" => {
                self.requested_collaboration = Some(params["value"].clone());
                Ok(json!({}))
            }
            _ => panic!("unexpected handshake request {method}"),
        };
        self.next = Some(Incoming::Response { id: 1, result });
        Ok(1)
    }

    fn respond(&mut self, _: &Value, _: Value) -> io::Result<()> {
        unreachable!("the fixture does not issue requests")
    }

    fn respond_error(&mut self, _: &Value, _: i64, _: &str) -> io::Result<()> {
        unreachable!("the fixture does not issue requests")
    }

    fn recv(&mut self, _: Duration) -> Result<Incoming, RecvTimeoutError> {
        self.next.take().ok_or(RecvTimeoutError::Disconnected)
    }
}

fn options() -> SessionOptions {
    SessionOptions {
        kind: BackendKind::Codex,
        program: "codex-acp".into(),
        args: vec![],
        cwd: "/tmp".into(),
        env: vec![],
        meta: Some(
            json!({"norma": {"config": {"shell_environment_policy": {"set": {"NORMA_BRAIN_TOKEN": "staff-token"}}}}}),
        ),
        mode: session_mode(BackendKind::Codex).map(str::to_owned),
        model: None,
        effort: None,
        effort_config_id: None,
        strict_model: false,
        strict_effort: false,
        handshake_timeout: Duration::from_secs(1),
        staff_shell: Some("/tmp/norma".into()),
        staff_sandbox: None,
        deny_all_permissions: false,
    }
}

/// 场景：Codex 幕僚需实际执行 Norma 派发命令，项目写入仍交给 Worker。
/// 数据构造：模拟 ACP 2.2.2 分别应用沙箱模式与协作模式的请求。
/// 执行过程：以同一后端分别完成幕僚握手与非幕僚握手。
/// 预期结果：幕僚使用默认协作模式和只读沙箱，非幕僚保持原有工作区写入模式。
#[test]
fn codex_staff_uses_default_collaboration_with_read_only_sandbox() {
    let mut staff = CodexRpc::new();
    let mut other = CodexRpc::new();
    let cancel = AtomicBool::new(false);
    handshake(&mut staff, &options(), &cancel, true, true, &mut || {}).expect("staff handshake");
    handshake(&mut other, &options(), &cancel, false, true, &mut || {})
        .expect("non-staff handshake");
    assert_eq!(
        staff.requested_collaboration,
        Some(json!("default")),
        "幕僚必须显式请求默认协作模式"
    );
    assert_eq!(
        staff.session_params["_meta"]["norma"]["config"]["shell_environment_policy"]["set"]
            ["NORMA_BRAIN_TOKEN"],
        "staff-token",
        "提问 feature 不能覆盖共享会话 token"
    );
    assert_eq!(staff.sandbox, "read-only", "幕僚不能直接写项目文件");
    let question_feature = |rpc: &CodexRpc| {
        rpc.session_params["_meta"]["norma"]["config"]["features"]
            ["default_mode_request_user_input"]
            .as_bool()
    };
    assert_eq!(question_feature(&staff), Some(true), "幕僚保留原生提问工具");
    assert_eq!(question_feature(&other), None, "非幕僚不覆盖提问配置");
    assert_eq!(other.requested_collaboration, None, "非幕僚不切换协作模式");
    assert_eq!(other.sandbox, "workspace-write", "非幕僚仍使用既有沙箱");
}

/// 场景：适配器拒绝设置幕僚的只读沙箱或默认协作模式。
/// 数据构造：分别模拟 `session/set_mode` 和 `session/set_config_option` 返回 Invalid params。
/// 执行过程：尝试为 Codex 幕僚建会话。
/// 预期结果：两个必需配置有一个失败即关闭会话并返回原错误。
#[test]
fn codex_staff_closes_session_when_required_mode_is_rejected() {
    for method in ["session/set_mode", "session/set_config_option"] {
        let mut staff = CodexRpc::new();
        staff.reject = Some(method);
        let cancel = AtomicBool::new(false);
        let result = handshake(&mut staff, &options(), &cancel, true, true, &mut || {});
        assert!(
            matches!(result, Err(crate::acp::client::AcpError::Remote(_))),
            "{method} 被拒绝后须报告握手失败"
        );
        assert!(staff.closed, "应关闭已创建的会话，避免在共用连接上残留");
    }
}

struct AntigravityRpc {
    mode: Option<Value>,
    configs: Vec<(String, Value)>,
    reject_thought_level: bool,
    reject_mode: bool,
    close_on_config: bool,
    next: Option<Incoming>,
}

impl AntigravityRpc {
    fn new(reject_thought_level: bool) -> Self {
        Self {
            mode: None,
            configs: Vec::new(),
            reject_thought_level,
            reject_mode: false,
            close_on_config: false,
            next: None,
        }
    }
}

impl Rpc for AntigravityRpc {
    fn send_request(&mut self, method: &str, params: Value) -> io::Result<u64> {
        if self.close_on_config && method == "session/set_config_option" {
            self.next = None;
            return Ok(1);
        }
        let result = match method {
            "initialize" => Ok(json!({})),
            "session/new" => Ok(json!({"sessionId": "agy-session"})),
            "session/set_mode" => {
                self.mode = Some(params["modeId"].clone());
                if self.reject_mode {
                    Err(json!({"code": -32602, "message": "Invalid mode"}))
                } else {
                    Ok(json!({}))
                }
            }
            "session/set_config_option" => {
                let id = params["configId"].as_str().unwrap_or_default().to_string();
                let val = params["value"].clone();
                self.configs.push((id.clone(), val));
                if self.reject_thought_level && id == "thought_level" {
                    Err(json!({"code": -32602, "message": "Thinking level not offered"}))
                } else {
                    Ok(json!({}))
                }
            }
            _ => panic!("unexpected antigravity handshake request {method}"),
        };
        self.next = Some(Incoming::Response { id: 1, result });
        Ok(1)
    }

    fn respond(&mut self, _: &Value, _: Value) -> io::Result<()> {
        unreachable!("the fixture does not issue requests")
    }

    fn respond_error(&mut self, _: &Value, _: i64, _: &str) -> io::Result<()> {
        unreachable!("the fixture does not issue requests")
    }

    fn recv(&mut self, _: Duration) -> Result<Incoming, RecvTimeoutError> {
        self.next.take().ok_or(RecvTimeoutError::Disconnected)
    }
}

/// 场景：Antigravity 握手须按先 model 后 thought_level 的顺序设置，且不支持思考等级的模型报错时握手仍继续。
/// 数据构造：两个 AntigravityRpc 假连接，分别接受和拒绝 thought_level；SessionOptions 指定模型与 effort。
/// 执行过程：分别运行 handshake。
/// 预期结果：
///   - 正断言：mode 设为 default；先发 model 再发 thought_level（不发 reasoning_effort）；拒绝 thought_level 时仍成功返回会话
///   - 负断言：不能发送 Codex 专用的 reasoning_effort 或 collaboration_mode
#[test]
fn antigravity_handshake_sets_default_mode_model_and_thought_level() {
    let opts = SessionOptions {
        kind: BackendKind::Antigravity,
        program: "agy".into(),
        args: vec!["acp".into()],
        cwd: "/tmp".into(),
        env: vec![],
        meta: None,
        mode: session_mode(BackendKind::Antigravity).map(str::to_owned),
        model: Some("gemini-4-hydrogen".into()),
        effort: Some("low".into()),
        effort_config_id: None,
        strict_model: false,
        strict_effort: false,
        handshake_timeout: Duration::from_secs(1),
        staff_shell: Some("/tmp/norma".into()),
        staff_sandbox: None,
        deny_all_permissions: false,
    };
    let cancel = AtomicBool::new(false);
    let mut normal = AntigravityRpc::new(false);
    let (sid, _) = handshake(&mut normal, &opts, &cancel, true, true, &mut || {})
        .expect("normal antigravity handshake");
    assert_eq!(sid, "agy-session", "应返回会话 id");
    assert_eq!(
        normal.mode,
        Some(json!("default")),
        "应显式设为 default 模式"
    );
    assert_eq!(
        normal.configs,
        vec![
            ("model".into(), json!("gemini-4-hydrogen")),
            ("thought_level".into(), json!("low")),
        ],
        "应先设 model 再设 thought_level，且不发 reasoning_effort"
    );

    let mut orchestrator = AntigravityRpc::new(true);
    let (sid2, _) = handshake(&mut orchestrator, &opts, &cancel, true, true, &mut || {})
        .expect("thought_level 被拒绝时握手仍应成功");
    assert_eq!(
        sid2, "agy-session",
        "thought_level 不支持时不应中断会话创建"
    );

    let mut bad_mode = AntigravityRpc::new(false);
    bad_mode.reject_mode = true;
    assert!(
        matches!(
            handshake(&mut bad_mode, &opts, &cancel, true, true, &mut || {}),
            Err(crate::acp::client::AcpError::Remote(_))
        ),
        "Antigravity 幕僚 set_mode 失败必须中止握手，不得降级放行"
    );

    let mut closed = AntigravityRpc::new(false);
    closed.close_on_config = true;
    assert!(
        matches!(
            handshake(&mut closed, &opts, &cancel, true, true, &mut || {}),
            Err(crate::acp::client::AcpError::Closed)
        ),
        "握手期间适配器断开连接不得被吞掉"
    );
}

/// 场景：工作空间显式覆写模型或强度被适配器拒绝时（strict=true），握手必须显式返回 ConfigRejected，不得静默忽略。
/// 数据构造：AntigravityRpc 拒绝 thought_level；将 strict_effort 设为 true 后调用 handshake。
/// 预期结果：返回 Err(AcpError::ConfigRejected { config_id: "thought_level", value: "high", .. })。
#[test]
fn strict_effort_override_surfaces_config_rejected_error() {
    let opts = SessionOptions {
        kind: BackendKind::Antigravity,
        program: "agy".into(),
        args: vec!["acp".into()],
        cwd: "/tmp".into(),
        env: vec![],
        meta: None,
        mode: session_mode(BackendKind::Antigravity).map(str::to_owned),
        model: Some("orchestrator".into()),
        effort: Some("high".into()),
        effort_config_id: Some("thought_level".into()),
        strict_model: false,
        strict_effort: true,
        handshake_timeout: Duration::from_secs(1),
        staff_shell: Some("/tmp/norma".into()),
        staff_sandbox: None,
        deny_all_permissions: false,
    };
    let cancel = AtomicBool::new(false);
    let mut rpc = AntigravityRpc::new(true);
    let err = handshake(&mut rpc, &opts, &cancel, true, true, &mut || {})
        .expect_err("显式工作空间强度覆写被拒绝时必须报错");
    assert!(
        matches!(
            err,
            crate::acp::client::AcpError::ConfigRejected {
                ref config_id,
                ref value,
                ..
            } if config_id == "thought_level" && value == "high"
        ),
        "错误必须是带精确字段的 ConfigRejected，实际：{err:?}"
    );
}

/// 场景：Codex 工作空间常驻幕僚握手必须使用 `agent-full-access`，同时保留原生提问能力且不注入写目录沙盒。
/// 数据构造：无 `staff_sandbox` 的 Codex `SessionOptions` 与 `CodexRpc`。
/// 执行过程：以 `AcpSessionRole::WorkspaceStaff` 调用 `handshake_role`。
/// 预期结果：
///   - 正断言：`modeId == "agent-full-access"`、`collaboration_mode == "default"`、`default_mode_request_user_input == true`；
///   - 负断言：`_meta.norma.config.sandbox_workspace_write` 必须为空，不注入受限写根目录。
#[test]
fn codex_workspace_staff_uses_agent_full_access_with_native_questions() {
    let mut rpc = CodexRpc::new();
    let mut opts = options();
    opts.mode = crate::backend::workspace_staff_session_mode(BackendKind::Codex).map(str::to_owned);
    opts.staff_shell = None;
    let cancel = AtomicBool::new(false);
    super::handshake_role(
        &mut rpc,
        &opts,
        &cancel,
        crate::acp::antigravity_config::AcpSessionRole::WorkspaceStaff,
        true,
        &mut || {},
    )
    .expect("codex workspace staff handshake");
    assert_eq!(
        rpc.sandbox, "agent-full-access",
        "Codex 工作空间幕僚必须使用最高权限 agent-full-access 模式"
    );
    assert_eq!(
        rpc.requested_collaboration,
        Some(json!("default")),
        "Codex 工作空间幕僚仍须使用 default 协作模式"
    );
    assert_eq!(
        rpc.session_params["_meta"]["norma"]["config"]["features"]
            ["default_mode_request_user_input"],
        json!(true),
        "Codex 工作空间幕僚应保留原生提问工具"
    );
    assert!(
        rpc.session_params["_meta"]["norma"]["config"]["sandbox_workspace_write"].is_null(),
        "工作空间幕僚不应注入受限的 writable_roots"
    );
}

/// 场景：Claude 工作空间幕僚请求 `bypassPermissions` 被适配器拒绝（如 root 或旧版）时，自动回退 `default` 并完成握手。
/// 数据构造：模拟 `session/set_mode("bypassPermissions")` 返回 `-32602`，`"default"` 返回成功。
/// 执行过程：以 `AcpSessionRole::WorkspaceStaff` 调用 `handshake_role`。
/// 预期结果：握手成功，实际依次发送 `bypassPermissions` 与 `default` 两次 `session/set_mode`。
#[test]
fn claude_workspace_staff_falls_back_to_default_when_bypass_rejected() {
    struct ClaudeRpc {
        modes: Vec<Value>,
        next: Option<Incoming>,
    }
    impl Rpc for ClaudeRpc {
        fn send_request(&mut self, method: &str, params: Value) -> io::Result<u64> {
            let result = match method {
                "initialize" => Ok(json!({})),
                "session/new" => Ok(json!({"sessionId": "claude-ws"})),
                "session/set_mode" => {
                    let mode = params["modeId"].clone();
                    self.modes.push(mode.clone());
                    if mode == "bypassPermissions" {
                        Err(json!({"code": -32602, "message": "bypass disabled"}))
                    } else {
                        Ok(json!({}))
                    }
                }
                _ => panic!("unexpected claude handshake request {method}"),
            };
            self.next = Some(Incoming::Response { id: 1, result });
            Ok(1)
        }
        fn respond(&mut self, _: &Value, _: Value) -> io::Result<()> {
            unreachable!()
        }
        fn respond_error(&mut self, _: &Value, _: i64, _: &str) -> io::Result<()> {
            unreachable!()
        }
        fn recv(&mut self, _: Duration) -> Result<Incoming, RecvTimeoutError> {
            self.next.take().ok_or(RecvTimeoutError::Disconnected)
        }
    }
    let mut rpc = ClaudeRpc {
        modes: Vec::new(),
        next: None,
    };
    let opts = SessionOptions {
        kind: BackendKind::ClaudeCode,
        program: "claude-agent-acp".into(),
        args: vec![],
        cwd: "/tmp".into(),
        env: vec![],
        meta: crate::backend::workspace_staff_session_meta(BackendKind::ClaudeCode, None, &[]),
        mode: crate::backend::workspace_staff_session_mode(BackendKind::ClaudeCode)
            .map(str::to_owned),
        model: None,
        effort: None,
        effort_config_id: None,
        strict_model: false,
        strict_effort: false,
        handshake_timeout: Duration::from_secs(1),
        staff_shell: None,
        staff_sandbox: None,
        deny_all_permissions: false,
    };
    let cancel = AtomicBool::new(false);
    let (sid, _) = super::handshake_role(
        &mut rpc,
        &opts,
        &cancel,
        crate::acp::antigravity_config::AcpSessionRole::WorkspaceStaff,
        true,
        &mut || {},
    )
    .expect("claude fallback handshake should succeed");
    assert_eq!(sid, "claude-ws", "回退后应返回创建好的会话 id");
    assert_eq!(
        rpc.modes,
        vec![json!("bypassPermissions"), json!("default")],
        "bypassPermissions 被拒绝后应立即回退为 default"
    );
}
