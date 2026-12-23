//! 建会话的握手：initialize、session/new、模式和模型。连接可以是独占的，也可以是共用的。
use super::client::{AcpError, SessionOptions};
use super::wire::Rpc;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

#[cfg(test)]
#[path = "../../tests/unit/acp_handshake_tests.rs"]
mod tests;

pub(crate) fn handshake(
    conn: &mut dyn Rpc,
    options: &SessionOptions,
    cancel: &AtomicBool,
    staff: bool,
    initialize: bool,
    on_initialized: &mut dyn FnMut(),
) -> Result<(String, Value), AcpError> {
    let role = if staff {
        super::antigravity_config::AcpSessionRole::Staff
    } else {
        super::antigravity_config::AcpSessionRole::Main
    };
    handshake_role(conn, options, cancel, role, initialize, on_initialized)
}

pub(crate) fn handshake_role(
    conn: &mut dyn Rpc,
    options: &SessionOptions,
    cancel: &AtomicBool,
    role: super::antigravity_config::AcpSessionRole,
    initialize: bool,
    on_initialized: &mut dyn FnMut(),
) -> Result<(String, Value), AcpError> {
    use super::antigravity_config::AcpSessionRole;
    if cancel.load(Ordering::Relaxed) {
        return Err(AcpError::Cancelled);
    }
    let interactive = matches!(
        role,
        AcpSessionRole::Staff | AcpSessionRole::WorkspaceStaff | AcpSessionRole::MapWorker
    );
    let deadline = Instant::now() + options.handshake_timeout;
    if initialize {
        let mut capabilities =
            json!({"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false});
        if interactive {
            capabilities["elicitation"] = json!({"form": {}});
        }
        call(
            conn,
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": capabilities}),
            deadline,
            cancel,
        )?;
        // 连接只能初始化一次；之后 session/new 失败也不能再来一遍。
        on_initialized();
    }
    let codex_interactive = interactive && options.kind == crate::backend::BackendKind::Codex;
    let agy_interactive = interactive && options.kind == crate::backend::BackendKind::Antigravity;
    let mut params = json!({"cwd": options.cwd, "mcpServers": []});
    if let Some(meta) = &options.meta {
        params["_meta"] = meta.clone();
    }
    if codex_interactive {
        // Default 协作模式也要能通过原生问题卡请用户补充信息。
        params["_meta"]["norma"]["config"]["features"]["default_mode_request_user_input"] =
            json!(true);
        if let Some(sandbox) = &options.staff_sandbox {
            let mut roots = vec![sandbox.sandbox_dir.to_string_lossy().into_owned()];
            for root in &sandbox.project_roots {
                let s = root.to_string_lossy().into_owned();
                if !roots.contains(&s) {
                    roots.push(s);
                }
            }
            params["_meta"]["norma"]["config"]["sandbox_workspace_write"]["writable_roots"] =
                json!(roots);
        }
    }
    let created = call(conn, "session/new", params, deadline, cancel)?;
    let session_id = created["sessionId"]
        .as_str()
        .ok_or_else(|| AcpError::Remote("session/new 没有返回 sessionId".into()))?
        .to_string();
    // 工作空间常驻幕僚使用 agent-full-access；MapWorker 与多项目沙盒 Staff 用 workspace-write；旧单任务无沙盒 Staff 保持 read-only。
    let mode = if codex_interactive {
        match role {
            AcpSessionRole::WorkspaceStaff => Some("agent-full-access"),
            AcpSessionRole::MapWorker => Some("workspace-write"),
            _ if options.staff_sandbox.is_some() => Some("workspace-write"),
            _ => Some("read-only"),
        }
    } else {
        options.mode.as_deref()
    };
    if let Some(mode) = mode {
        if let Err(error) = call(
            conn,
            "session/set_mode",
            json!({"sessionId": session_id, "modeId": mode}),
            deadline,
            cancel,
        ) {
            if codex_interactive {
                let _ = conn.send_request("session/close", json!({"sessionId": session_id}));
                return Err(error);
            }
            if agy_interactive
                || matches!(
                    error,
                    AcpError::Cancelled | AcpError::Closed | AcpError::Timeout
                )
            {
                return Err(error);
            }
            if role == AcpSessionRole::WorkspaceStaff
                && options.kind == crate::backend::BackendKind::ClaudeCode
                && mode == "bypassPermissions"
                && matches!(error, AcpError::Remote(_))
            {
                tracing::warn!(%error, "Claude bypassPermissions 模式被拒绝，回退到 default");
                if let Err(fallback_error) = call(
                    conn,
                    "session/set_mode",
                    json!({"sessionId": session_id, "modeId": "default"}),
                    deadline,
                    cancel,
                ) {
                    if matches!(
                        fallback_error,
                        AcpError::Cancelled | AcpError::Closed | AcpError::Timeout
                    ) {
                        return Err(fallback_error);
                    }
                    tracing::warn!(error = %fallback_error, "Claude default 模式回退失败");
                }
            } else {
                tracing::warn!(%error, mode, "大脑会话模式设置失败");
            }
        }
    }
    let collaboration = codex_interactive.then(|| "default".to_owned());
    let default_effort_config = match options.kind {
        crate::backend::BackendKind::Antigravity => "thought_level",
        _ => "reasoning_effort",
    };
    let effort_config = options
        .effort_config_id
        .as_deref()
        .unwrap_or(default_effort_config);
    let configs = [
        ("collaboration_mode", &collaboration),
        ("model", &options.model),
        (effort_config, &options.effort),
    ];
    for (config_id, value) in configs {
        let Some(value) = value else { continue };
        if let Err(error) = call(
            conn,
            "session/set_config_option",
            json!({"sessionId": session_id, "configId": config_id, "value": value}),
            deadline,
            cancel,
        ) {
            let strict = (config_id == "model" && options.strict_model)
                || (config_id == effort_config && options.strict_effort);
            if codex_interactive
                && (config_id == "collaboration_mode"
                    || strict
                    || matches!(
                        error,
                        AcpError::Cancelled | AcpError::Closed | AcpError::Timeout
                    ))
            {
                let _ = conn.send_request("session/close", json!({"sessionId": session_id}));
            }
            if codex_interactive && config_id == "collaboration_mode" {
                return Err(error);
            }
            if matches!(
                error,
                AcpError::Cancelled | AcpError::Closed | AcpError::Timeout
            ) {
                return Err(error);
            }
            if strict {
                return Err(AcpError::ConfigRejected {
                    config_id: config_id.to_owned(),
                    value: value.clone(),
                    reason: error.to_string(),
                });
            }
            tracing::warn!(%error, config_id, value, "大脑会话设置失败");
        }
    }
    Ok((session_id, created))
}

pub(crate) fn call(
    conn: &mut dyn Rpc,
    method: &str,
    params: Value,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Value, AcpError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(AcpError::Cancelled);
    }
    let id = conn
        .send_request(method, params)
        .map_err(|_| AcpError::Closed)?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(AcpError::Cancelled);
        }
        let wait = deadline.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            return Err(AcpError::Timeout);
        }
        match conn.recv(wait.min(std::time::Duration::from_millis(200))) {
            Ok(super::wire::Incoming::Response { id: rid, result }) if rid == id => {
                return result.map_err(|error| AcpError::Remote(error.to_string()));
            }
            Ok(super::wire::Incoming::Request { id, .. }) => {
                let _ = conn.respond_error(&id, -32601, "unsupported");
            }
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return Err(AcpError::Closed),
        }
    }
}
