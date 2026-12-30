//! 推进图 ACP 连接和审批回传。
use super::*;

pub(super) fn options(spec: &MapWorkerLaunchSpec, token: &str) -> SessionOptions {
    let cwd = spec
        .project_roots
        .first()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let route_id = format!("map-worker:{}:{}", spec.ws_id, spec.map.id);
    let base_env = super::super::config::adapter_env("", &spec.ws_id, &route_id);
    SessionOptions {
        kind: spec.backend.kind,
        program: spec.backend.program.clone(),
        args: spec.backend.args.clone(),
        cwd,
        env: map_worker_env(&base_env, token, &spec.ws_id),
        meta: brain::backend::map_worker_session_meta(
            spec.backend.kind,
            spec.model.as_deref(),
            &spec.project_roots,
        ),
        mode: brain::backend::session_mode(spec.backend.kind).map(str::to_owned),
        model: spec.model.clone(),
        effort: spec.effort.clone(),
        effort_config_id: None,
        strict_model: spec.model.is_some(),
        strict_effort: spec.effort.is_some(),
        handshake_timeout: Duration::from_secs(60),
        staff_shell: None,
        staff_sandbox: None,
        deny_all_permissions: false,
    }
}

pub(super) fn open_worker_session(
    spec: &MapWorkerLaunchSpec,
    token: &str,
    cancel: &AtomicBool,
    declined: Arc<AtomicBool>,
) -> Result<AcpSession, AcpError> {
    let mut options = options(spec, token);
    if spec.project_roots.is_empty() {
        options.cwd = spec
            .store
            .sandbox_dir(&spec.ws_id)
            .map_err(AcpError::Spawn)?;
    }
    let scope = WorkerScope::for_map(&spec.map);
    let policy = WorkerPermissionPolicy {
        scope,
        norma_bin: spec.norma_bin.clone(),
        project_roots: spec.project_roots.clone(),
        brain_state_root: Some(spec.state_dir.clone()),
    };
    let mut session = AcpSession::start_map_worker_cancellable(&options, policy, cancel)?;
    let store = spec.store.clone();
    let (ws, map) = (spec.ws_id.clone(), spec.map.id.clone());
    let tx = spec.ui_tx.clone();
    let ws_id = spec.ws_id.clone();
    let on_close: brain::acp::worker_hosts::WorkerRequestClosed = Arc::new(move |id, accepted| {
        if !accepted {
            declined.store(true, Ordering::Relaxed);
        }
        let _ = tx.try_send(MapWorkerUiEvent::RequestClosed {
            ws_id: ws_id.clone(),
            id,
        });
    });
    let perm_tx = spec.ui_tx.clone();
    let perm_ws = spec.ws_id.clone();
    session.set_permission_host(Some(
        PermissionHost::new(
            spec.map.id.clone(),
            Arc::new(move |request| {
                let (reply_tx, reply_rx) = mpsc::channel();
                let _ = perm_tx.try_send(MapWorkerUiEvent::PermissionRequested {
                    ws_id: perm_ws.clone(),
                    request,
                    reply_tx,
                });
                reply_rx
            }),
        )
        .on_close(on_close.clone())
        .with_history({
            let (store, ws, map) = (store.clone(), ws.clone(), map.clone());
            Arc::new(move |key, denied| store.permission_history(&ws, &map, key, denied))
        })
        .with_reservation(Arc::new(move |key| {
            store.claim_worker_effect(&ws, &map, key).unwrap_or(false)
        }))
        .with_full_autonomy(spec.autonomy.flag()),
    ));
    let q_tx = spec.ui_tx.clone();
    let q_ws = spec.ws_id.clone();
    session.set_workspace_question_host(Some(
        WorkspaceQuestionHost::new(
            spec.map.id.clone(),
            Arc::new(move |request| {
                let (reply_tx, reply_rx) = mpsc::channel();
                let _ = q_tx.try_send(MapWorkerUiEvent::QuestionRequested {
                    ws_id: q_ws.clone(),
                    request,
                    reply_tx,
                });
                reply_rx
            }),
        )
        .on_close(on_close),
    ));
    Ok(session)
}

/// 首批只运行 E2E 启动器在隔离目录中写入并固定摘要的 ACP 脚本。
pub(super) fn fixture_allowed(spec: &MapWorkerLaunchSpec) -> bool {
    if !cfg!(debug_assertions)
        || spec.backend.kind != brain::backend::BackendKind::ClaudeCode
        || !spec.backend.args.is_empty()
    {
        return false;
    }
    let Some(root) = std::env::var_os("NORMA_TEST_DATA_ROOT").map(PathBuf::from) else {
        return false;
    };
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    let Ok(file) = spec.backend.program.canonicalize() else {
        return false;
    };
    if root.parent().is_none()
        || !file.starts_with(root)
        || !file.ends_with("adapters/node_modules/.bin/claude-agent-acp")
    {
        return false;
    }
    std::fs::read_to_string(file).is_ok_and(|script| {
        std::env::var("NORMA_HOST_FIXTURE_SHA256").ok()
            == Some(brain::knowledge_map::hosted::digest(&script))
    })
}
