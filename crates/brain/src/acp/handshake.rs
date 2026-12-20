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
    if cancel.load(Ordering::Relaxed) {
        return Err(AcpError::Cancelled);
    }
    let deadline = Instant::now() + options.handshake_timeout;
    if initialize {
        let mut capabilities =
            json!({"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false});
        if staff {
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
    let codex_staff = staff && options.kind == crate::backend::BackendKind::Codex;
    let agy_staff = staff && options.kind == crate::backend::BackendKind::Antigravity;
    let mut params = json!({"cwd": options.cwd, "mcpServers": []});
    if let Some(meta) = &options.meta {
        params["_meta"] = meta.clone();
    }
    if codex_staff {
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
    // 有多项目沙盒策略时启用 workspace-write（真实边界由 permission.rs 按 project_roots 逐次审核）；
    // 旧单任务模式无 staff_sandbox 时保持 read-only。
    let mode = if codex_staff {
        if options.staff_sandbox.is_some() {
            Some("workspace-write")
        } else {
            Some("read-only")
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
            // Codex 幕僚须确认只读沙箱、Antigravity 幕僚须确认 default 模式；断连/超时/取消一律中止。
            if codex_staff {
                // 共用连接会继续运行，不能留下已创建但不可用的会话。
                let _ = conn.send_request("session/close", json!({"sessionId": session_id}));
                return Err(error);
            }
            if agy_staff
                || matches!(
                    error,
                    AcpError::Cancelled | AcpError::Closed | AcpError::Timeout
                )
            {
                return Err(error);
            }
            tracing::warn!(%error, mode, "大脑会话模式设置失败");
        }
    }
    let collaboration = codex_staff.then(|| "default".to_owned());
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
            if codex_staff
                && (config_id == "collaboration_mode"
                    || strict
                    || matches!(
                        error,
                        AcpError::Cancelled | AcpError::Closed | AcpError::Timeout
                    ))
            {
                let _ = conn.send_request("session/close", json!({"sessionId": session_id}));
            }
            if codex_staff && config_id == "collaboration_mode" {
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
