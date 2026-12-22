//! 推进图唯一 ACP Worker（Subagent）后台运行时注册表：
//! 保证 `(desktop_workspace_id, map_id)` 至多 1 个活跃进程；支持保活续发、信箱排队、显式打断、
//! 10 分钟闲置回收、多项目目录白名单、目录外/高危权限挂起与原生提问回传。

use brain::acp::worker_hosts::{
    WorkerPermissionReply, WorkerPermissionRequest, WorkerQuestionReply, WorkerQuestionRequest,
};
use brain::session_store::WorkspaceSessionStore;
use brain::staff::gate::Tokens;
use brain::{Backend, BackendKind};
use norma::protocol::{
    KnowledgeMap, MapWorkerRun, MapWorkerTraceEntry, Wish, WorkspaceProjectSummary,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};

pub(crate) struct WorkerAutonomy {
    active: AtomicBool,
    enabled: Arc<AtomicBool>,
    changes: Mutex<Vec<bool>>,
}

impl Default for WorkerAutonomy {
    fn default() -> Self {
        Self {
            active: AtomicBool::new(false),
            enabled: Arc::new(AtomicBool::new(false)),
            changes: Mutex::new(Vec::new()),
        }
    }
}

impl WorkerAutonomy {
    pub(crate) fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub(crate) fn enable(&self) -> bool {
        let mut changes = self.changes.lock().unwrap_or_else(|e| e.into_inner());
        if !self.active.load(Ordering::Acquire) {
            return false;
        }
        if self.enabled.swap(true, Ordering::AcqRel) {
            return false;
        }
        changes.push(true);
        true
    }

    pub(crate) fn set_active(&self, active: bool) {
        let mut changes = self.changes.lock().unwrap_or_else(|e| e.into_inner());
        self.active.store(active, Ordering::Release);
        if !active && self.enabled.swap(false, Ordering::AcqRel) {
            changes.push(false);
        }
    }

    pub(crate) fn take_leading_enable(&self) -> bool {
        let mut changes = self.changes.lock().unwrap_or_else(|e| e.into_inner());
        if changes.first() == Some(&true) {
            changes.remove(0);
            true
        } else {
            false
        }
    }

    pub(crate) fn take_changes(&self) -> Vec<bool> {
        std::mem::take(&mut *self.changes.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub(super) fn flag(&self) -> Arc<AtomicBool> {
        self.enabled.clone()
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct MapWorkerKey {
    pub ws_id: String,
    pub map_id: String,
}

pub(super) enum WorkerCommand {
    Prompt {
        resume: bool,
        text: String,
        focus_node_id: Option<String>,
    },
    Pause,
    Shutdown,
}

pub(super) enum MapWorkerUiEvent {
    Snapshot {
        ws_id: String,
        map: Box<KnowledgeMap>,
    },
    RunUpdated {
        ws_id: String,
        run: MapWorkerRun,
    },
    TraceAppended {
        ws_id: String,
        map_id: String,
        entry: MapWorkerTraceEntry,
    },
    PermissionRequested {
        ws_id: String,
        request: WorkerPermissionRequest,
        reply_tx: Sender<WorkerPermissionReply>,
    },
    QuestionRequested {
        ws_id: String,
        request: WorkerQuestionRequest,
        reply_tx: Sender<WorkerQuestionReply>,
    },
    RequestClosed {
        ws_id: String,
        id: String,
    },
    TurnFinished {
        ws_id: String,
        map_id: String,
        run: MapWorkerRun,
        summary: String,
        error: Option<String>,
        leftover_running_nodes: Vec<String>,
    },
    Exited {
        ws_id: String,
        map_id: String,
        run_id: String,
    },
}

pub(super) struct MapWorkerLaunchSpec {
    pub ws_id: String,
    pub map: KnowledgeMap,
    pub wish: Option<Wish>,
    pub projects: Vec<WorkspaceProjectSummary>,
    pub project_roots: Vec<PathBuf>,
    pub backend: Backend,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub focus_node_id: Option<String>,
    pub prompt_override: Option<String>,
    pub norma_bin: PathBuf,
    pub state_dir: PathBuf,
    pub store: Arc<WorkspaceSessionStore>,
    pub tokens: Tokens,
    pub ui_tx: async_channel::Sender<MapWorkerUiEvent>,
    pub autonomy: Arc<WorkerAutonomy>,
}

struct LiveHandle {
    run_id: String,
    token: String,
    backend: BackendKind,
    model: Option<String>,
    effort: Option<String>,
    project_roots: Vec<PathBuf>,
    grant: Option<norma::protocol::MapWorkerGrant>,
    inbox_tx: Sender<WorkerCommand>,
    turn_cancel: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    queued: Arc<AtomicUsize>,
    tokens: Tokens,
    autonomy: Arc<WorkerAutonomy>,
}

impl LiveHandle {
    fn terminate(&self) {
        self.autonomy.set_active(false);
        self.shutdown.store(true, Ordering::Relaxed);
        self.turn_cancel.store(true, Ordering::Relaxed);
        let _ = self.inbox_tx.send(WorkerCommand::Shutdown);
        self.tokens.revoke_map_worker(&self.token);
    }
}

fn registry() -> &'static Mutex<BTreeMap<MapWorkerKey, LiveHandle>> {
    static REGISTRY: OnceLock<Mutex<BTreeMap<MapWorkerKey, LiveHandle>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(BTreeMap::new()))
}

pub(crate) fn active_run_id(ws_id: &str, map_id: &str) -> Option<String> {
    let key = MapWorkerKey {
        ws_id: ws_id.to_owned(),
        map_id: map_id.to_owned(),
    };
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .map(|h| h.run_id.clone())
}

pub(crate) fn run_autonomy(ws_id: &str, map_id: &str, run_id: &str) -> Option<Arc<WorkerAutonomy>> {
    let key = MapWorkerKey {
        ws_id: ws_id.into(),
        map_id: map_id.into(),
    };
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .filter(|handle| handle.run_id == run_id)
        .map(|handle| handle.autonomy.clone())
}

pub(crate) fn enable_autonomy(ws_id: &str, map_id: &str, run_id: &str) -> bool {
    run_autonomy(ws_id, map_id, run_id).is_some_and(|autonomy| autonomy.enable())
}

pub(crate) fn cancel_run_turn(ws_id: &str, map_id: &str, run_id: &str) -> bool {
    let key = MapWorkerKey {
        ws_id: ws_id.to_owned(),
        map_id: map_id.to_owned(),
    };
    let guard = registry().lock().unwrap_or_else(|e| e.into_inner());
    let Some(handle) = guard.get(&key).filter(|h| h.run_id == run_id) else {
        return false;
    };
    handle.autonomy.set_active(false);
    let _ = handle.inbox_tx.send(WorkerCommand::Pause);
    handle.turn_cancel.store(true, Ordering::Release);
    true
}

pub(crate) fn active_map_ids(ws_id: &str) -> BTreeSet<String> {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keys()
        .filter(|k| k.ws_id == ws_id)
        .map(|k| k.map_id.clone())
        .collect()
}

pub(crate) fn has_other_active_worker_sharing_repo(
    ws_id: &str,
    map_id: &str,
    roots: &[PathBuf],
) -> bool {
    if roots.is_empty() {
        return false;
    }
    let guard = registry().lock().unwrap_or_else(|e| e.into_inner());
    guard.iter().any(|(k, h)| {
        k.ws_id == ws_id && k.map_id != map_id && h.project_roots.iter().any(|r| roots.contains(r))
    })
}

/// 与发信方共用注册表锁，使读取信箱与重置打断标记不可分割。迟到的打断会作用于下一次 prompt。
pub(super) fn drain_commands(
    inbox: &mpsc::Receiver<WorkerCommand>,
    cancel: &AtomicBool,
) -> Vec<WorkerCommand> {
    let _guard = registry().lock().unwrap_or_else(|e| e.into_inner());
    cancel.store(false, Ordering::Release);
    inbox.try_iter().collect()
}

pub(super) fn send_to_live(
    ws_id: &str,
    map_id: &str,
    text: String,
    interrupt: bool,
    resume: bool,
    focus_node_id: Option<String>,
) -> Option<(String, usize)> {
    let key = MapWorkerKey {
        ws_id: ws_id.to_owned(),
        map_id: map_id.to_owned(),
    };
    let guard = registry().lock().unwrap_or_else(|e| e.into_inner());
    let handle = guard.get(&key)?;
    let queued = handle.queued.fetch_add(1, Ordering::Relaxed) + 1;
    let _ = handle.inbox_tx.send(WorkerCommand::Prompt {
        resume,
        text,
        focus_node_id,
    });
    if interrupt {
        handle.autonomy.set_active(false);
        handle.turn_cancel.store(true, Ordering::Release);
    }
    Some((handle.run_id.clone(), queued))
}

pub(super) fn cancel_current_turn(ws_id: &str, map_id: &str) -> Option<String> {
    let key = MapWorkerKey {
        ws_id: ws_id.to_owned(),
        map_id: map_id.to_owned(),
    };
    let guard = registry().lock().unwrap_or_else(|e| e.into_inner());
    let handle = guard.get(&key)?;
    handle.autonomy.set_active(false);
    let _ = handle.inbox_tx.send(WorkerCommand::Pause);
    handle.turn_cancel.store(true, Ordering::Release);
    Some(handle.run_id.clone())
}

pub(super) fn terminate_map_worker(ws_id: &str, map_id: &str) {
    let key = MapWorkerKey {
        ws_id: ws_id.to_owned(),
        map_id: map_id.to_owned(),
    };
    let old = registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
    if let Some(handle) = old {
        handle.terminate();
    }
}

pub(crate) fn shutdown_all_map_workers() {
    let drained: Vec<LiveHandle> = {
        let mut guard = registry().lock().unwrap_or_else(|e| e.into_inner());
        let keys: Vec<_> = guard.keys().cloned().collect();
        keys.into_iter().filter_map(|k| guard.remove(&k)).collect()
    };
    for handle in drained {
        handle.terminate();
    }
}

/// 启动或复用本推进图唯一 ACP Worker；引擎/模型/强度变更时自动优雅替换旧进程。
pub(super) fn start_or_resume(spec: MapWorkerLaunchSpec) -> (&'static str, String) {
    let key = MapWorkerKey {
        ws_id: spec.ws_id.clone(),
        map_id: spec.map.id.clone(),
    };
    let grant = spec
        .map
        .worker_config
        .as_ref()
        .and_then(|c| c.grant.clone());
    let same_config = {
        let guard = registry().lock().unwrap_or_else(|e| e.into_inner());
        guard.get(&key).map(|h| {
            let matches = h.backend == spec.backend.kind
                && h.model == spec.model
                && h.effort == spec.effort
                && h.grant
                    .as_ref()
                    .map(|g| (&g.confirmed_goal, g.confirmed_at_ms))
                    == grant
                        .as_ref()
                        .map(|g| (&g.confirmed_goal, g.confirmed_at_ms))
                && h.project_roots == spec.project_roots;
            (matches, h.run_id.clone())
        })
    };
    if let Some((true, run_id)) = same_config {
        let managed = spec.map.host_schedule.is_some();
        let text = spec.prompt_override.unwrap_or_else(|| {
            if managed {
                String::new()
            } else {
                "继续推进推进图上所有就绪的 AI 节点并实时更新状态。".to_owned()
            }
        });
        let interrupt = spec.focus_node_id.is_some();
        let _ = send_to_live(
            &spec.ws_id,
            &spec.map.id,
            text,
            interrupt,
            true,
            spec.focus_node_id,
        );
        return ("resumed", run_id);
    }
    if same_config.is_some() {
        terminate_map_worker(&spec.ws_id, &spec.map.id);
    }

    let run_id = format!("mwrun-{}", uuid::Uuid::new_v4().simple());
    let token = spec
        .tokens
        .mint_for_map_worker(&spec.ws_id, &spec.map.id, &run_id);
    let (inbox_tx, inbox_rx) = mpsc::channel();
    let turn_cancel = Arc::new(AtomicBool::new(false));
    let shutdown = Arc::new(AtomicBool::new(false));
    let queued = Arc::new(AtomicUsize::new(0));
    spec.autonomy.set_active(true);
    let shared_repo =
        has_other_active_worker_sharing_repo(&spec.ws_id, &spec.map.id, &spec.project_roots);

    let handle = LiveHandle {
        run_id: run_id.clone(),
        token: token.clone(),
        backend: spec.backend.kind,
        model: spec.model.clone(),
        effort: spec.effort.clone(),
        project_roots: spec.project_roots.clone(),
        grant,
        inbox_tx,
        turn_cancel: turn_cancel.clone(),
        shutdown: shutdown.clone(),
        queued: queued.clone(),
        tokens: spec.tokens.clone(),
        autonomy: spec.autonomy.clone(),
    };
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, handle);

    let thread_run_id = run_id.clone();
    std::thread::spawn(move || {
        super::map_worker_loop::run_worker_thread(super::map_worker_loop::WorkerThreadCtx {
            spec,
            run_id: thread_run_id,
            token,
            inbox_rx,
            turn_cancel,
            shutdown,
            queued,
            shared_repo,
        });
    });
    ("started", run_id)
}

pub(super) fn remove_if_matching(ws_id: &str, map_id: &str, run_id: &str) {
    let key = MapWorkerKey {
        ws_id: ws_id.to_owned(),
        map_id: map_id.to_owned(),
    };
    let mut guard = registry().lock().unwrap_or_else(|e| e.into_inner());
    if guard.get(&key).is_some_and(|h| h.run_id == run_id) {
        if let Some(handle) = guard.remove(&key) {
            handle.tokens.revoke_map_worker(&handle.token);
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/map_worker_autonomy_tests.rs"]
mod autonomy_tests;
