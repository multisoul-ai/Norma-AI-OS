//! 通过一次 ACP 会话握手探测后端真实的模型与按模型区分的强度档位能力。

use super::client::{AcpError, AcpSession, SessionOptions};
use crate::backend::{self, Backend, BackendKind};
use crate::model_config::{
    parse_config_catalog, parse_effort_from_config_response, BackendConfigCatalog,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const MAX_PER_MODEL_PROBES: usize = 24;
const PER_MODEL_PROBE_BUDGET: Duration = Duration::from_secs(6);

/// 建一次会话读出后端真实模型与对应推理强度档位，然后关闭会话。
pub fn discover_backend_catalog(
    backend: &Backend,
    cwd: PathBuf,
    env: Vec<(String, String)>,
) -> Result<BackendConfigCatalog, AcpError> {
    let options = SessionOptions {
        kind: backend.kind,
        program: backend.program.clone(),
        args: backend.args.clone(),
        cwd,
        env,
        meta: backend::session_meta(backend.kind, None, false),
        mode: None,
        staff_shell: None,
        staff_sandbox: None,
        deny_all_permissions: false,
        model: None,
        effort: None,
        effort_config_id: None,
        strict_model: false,
        strict_effort: false,
        handshake_timeout: Duration::from_secs(30),
    };
    let mut session = AcpSession::start(&options)?;
    let mut catalog = parse_config_catalog(backend.kind, session.created_payload());
    probe_per_model_efforts(
        &mut session,
        backend.kind,
        &mut catalog,
        PER_MODEL_PROBE_BUDGET,
    );
    Ok(catalog)
}

fn should_probe_per_model_efforts(kind: BackendKind, catalog: &BackendConfigCatalog) -> bool {
    if catalog.models.len() <= 1 {
        return false;
    }
    catalog.effort_config_id.is_some()
        || matches!(
            kind,
            BackendKind::Codex | BackendKind::Antigravity | BackendKind::ClaudeCode
        )
}

pub(crate) fn probe_per_model_efforts(
    session: &mut AcpSession,
    kind: BackendKind,
    catalog: &mut BackendConfigCatalog,
    budget: Duration,
) {
    if !should_probe_per_model_efforts(kind, catalog) {
        return;
    }
    let deadline = Instant::now() + budget;
    let default_id = catalog.default_model_id.clone();
    let mut probed = 0usize;
    for model in &mut catalog.models {
        if default_id.as_deref() == Some(model.id.as_str()) {
            continue;
        }
        if probed >= MAX_PER_MODEL_PROBES {
            break;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        probed += 1;
        match session.set_config_option("model", &model.id, remaining) {
            Ok(response) => {
                if let Some((effort_id, efforts)) =
                    parse_effort_from_config_response(kind, &response)
                {
                    if catalog.effort_config_id.is_none() {
                        catalog.effort_config_id = effort_id;
                    }
                    model.efforts = efforts;
                }
            }
            Err(AcpError::Timeout | AcpError::Closed | AcpError::Cancelled) => break,
            Err(_) => {}
        }
    }
}

/// 建一次会话读出后端可选的模型，然后关掉。用于设置页列出 Codex、OpenCode、Antigravity 的模型。
pub fn discover_models(
    backend: &crate::backend::Backend,
    cwd: PathBuf,
    env: Vec<(String, String)>,
) -> Result<Vec<crate::backend::ModelChoice>, AcpError> {
    Ok(super::discover::discover_backend_catalog(backend, cwd, env)?.model_choices())
}
