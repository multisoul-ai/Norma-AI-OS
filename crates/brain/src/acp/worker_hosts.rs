//! 工作空间级 ACP 审批 Host（`PermissionHost`）与提问 Host（`WorkspaceQuestionHost`）：
//! 支持将用户真实的审批决定与表单回答原路回传给挂起的 ACP 请求，替代旧版直接 `decline` 的行为。

pub use super::worker_policy::{WorkerPermissionDecision, WorkerPermissionPolicy};

use super::client::AcpError;
use super::questions::parse_form;
use super::trace::TraceItem;
use super::wire::Rpc;
#[path = "worker_approval.rs"]
mod approval;
use approval::PendingPermission;
use norma::protocol::{QuestionAnswer, QuestionItem};
use serde_json::{json, Map, Value};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

const HOST_WAIT_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkerPermissionRequest {
    pub request_id: String,
    pub map_id: String,
    pub tool: String,
    pub summary: String,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkerPermissionReply {
    pub allowed: bool,
}

pub type PermissionBroker =
    Arc<dyn Fn(WorkerPermissionRequest) -> Receiver<WorkerPermissionReply> + Send + Sync>;

/// 仅对真实提交给用户的请求通知一次。布尔值表示实际收到了授权或答案。
pub type WorkerRequestClosed = Arc<dyn Fn(String, bool) + Send + Sync>;

type History = Arc<dyn Fn(&str, bool) -> bool + Send + Sync>;
type Reservation = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// 将目录外/高危 ACP 权限请求挂起转发至幕僚聊天流，收到用户点击后回传真实 JSON-RPC 结果。
pub struct PermissionHost {
    map_id: String,
    broker: PermissionBroker,
    closed: Option<WorkerRequestClosed>,
    pending: Vec<PendingPermission>,
    rejected: std::collections::BTreeSet<String>,
    claimed: std::collections::BTreeSet<String>,
    reserve: Option<Reservation>,
    history: Option<History>,
    full_autonomy: Option<Arc<AtomicBool>>,
}

impl PermissionHost {
    pub fn new(map_id: impl Into<String>, broker: PermissionBroker) -> Self {
        Self {
            map_id: map_id.into(),
            broker,
            closed: None,
            pending: Vec::new(),
            rejected: Default::default(),
            claimed: Default::default(),
            reserve: None,
            history: None,
            full_autonomy: None,
        }
    }

    /// 只绑定当前推进图的本次运行。未绑定时，继续使用逐次审批。
    pub fn with_full_autonomy(mut self, enabled: Arc<AtomicBool>) -> Self {
        self.full_autonomy = Some(enabled);
        self
    }

    pub(super) fn autonomous(&self) -> bool {
        self.full_autonomy
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    }

    pub fn with_history(mut self, history: History) -> Self {
        self.history = Some(history);
        self
    }

    pub fn with_reservation(mut self, reserve: Reservation) -> Self {
        self.reserve = Some(reserve);
        self
    }

    pub(super) fn claim(&mut self, key: &str) -> bool {
        self.claimed.insert(key.to_owned()) && self.reserve.as_ref().is_none_or(|save| save(key))
    }

    pub fn on_close(mut self, callback: WorkerRequestClosed) -> Self {
        self.closed = Some(callback);
        self
    }

    pub(crate) fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkerQuestionRequest {
    pub question_id: String,
    pub map_id: String,
    pub items: Vec<QuestionItem>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkerQuestionReply {
    pub answers: Option<Vec<QuestionAnswer>>,
}

pub type WorkspaceQuestionBroker =
    Arc<dyn Fn(WorkerQuestionRequest) -> Receiver<WorkerQuestionReply> + Send + Sync>;

struct PendingWorkspaceQuestion {
    request_id: Option<String>,
    rpc_id: Value,
    items: Vec<QuestionItem>,
    rx: Receiver<WorkerQuestionReply>,
    deadline: Instant,
}

/// 工作空间级 ACP 原生提问 Host：将用户真实回答序列化为 `accept` + `content` 原路回传给挂起工具。
pub struct WorkspaceQuestionHost {
    map_id: String,
    broker: WorkspaceQuestionBroker,
    closed: Option<WorkerRequestClosed>,
    pending: Vec<PendingWorkspaceQuestion>,
}

impl WorkspaceQuestionHost {
    pub fn new(map_id: impl Into<String>, broker: WorkspaceQuestionBroker) -> Self {
        Self {
            map_id: map_id.into(),
            broker,
            closed: None,
            pending: Vec::new(),
        }
    }

    pub fn on_close(mut self, callback: WorkerRequestClosed) -> Self {
        self.closed = Some(callback);
        self
    }

    pub(crate) fn open(&mut self, rpc_id: &Value, params: &Value) -> bool {
        let Some(items) = parse_form(params) else {
            return false;
        };
        // 技术选择退回 Worker，不弹出用户表单，也不冒充用户代答。
        let request_id = items
            .iter()
            .any(|item| requires_human(&item.prompt))
            .then(|| format!("wq-{}", uuid::Uuid::new_v4().simple()));
        let rx = if let Some(question_id) = request_id.clone() {
            (self.broker)(WorkerQuestionRequest {
                question_id,
                map_id: self.map_id.clone(),
                items: items.clone(),
            })
        } else {
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = tx.send(WorkerQuestionReply { answers: None });
            rx
        };
        self.pending.push(PendingWorkspaceQuestion {
            request_id,
            rpc_id: rpc_id.clone(),
            items,
            rx,
            deadline: Instant::now() + HOST_WAIT_TIMEOUT,
        });
        true
    }

    pub(crate) fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }
}

/// 同一批次先收齐审批与人工答复，确定有无拒绝，再按原 RPC 编号交付。
pub(super) fn flush_worker_requests(
    conn: &mut dyn Rpc,
    mut permissions: Option<&mut PermissionHost>,
    mut questions: Option<&mut WorkspaceQuestionHost>,
    cancel: &AtomicBool,
    closing: bool,
    sink: &mut dyn FnMut(TraceItem),
) -> Result<Option<&'static str>, AcpError> {
    const DECLINED: &str = "staff.map_worker.request_declined";
    const LOST: &str = "staff.map_worker.request_disconnected";
    const EXPIRED: &str = "staff.map_worker.request_timeout";
    let mut reason = None;
    let mut answers = Vec::new();
    if let Some(host) = permissions.as_mut() {
        host.collect_permissions(cancel, closing, &mut reason);
    }
    if let Some(host) = questions.as_mut() {
        for item in &host.pending {
            let reply = match item.rx.try_recv() {
                _ if item.request_id.is_none() => None,
                _ if Instant::now() >= item.deadline => {
                    reason = Some(EXPIRED);
                    None
                }
                _ if closing || cancel.load(Ordering::Acquire) => {
                    reason = Some(LOST);
                    None
                }
                Ok(reply) => {
                    if reply.answers.is_none() {
                        reason = Some(DECLINED);
                    }
                    reply.answers
                }
                Err(TryRecvError::Disconnected) => {
                    reason = Some(LOST);
                    None
                }
                Err(TryRecvError::Empty) => continue,
            };
            answers.push((item.rpc_id.clone(), reply));
        }
    }
    let mut failed = false;
    if let Some(host) = permissions {
        failed = host.reply_permissions(conn, cancel, &mut reason, sink);
    }
    if let Some(host) = questions {
        host.pending.retain(|item| {
            let choice = answers.iter().find(|(id, _)| id == &item.rpc_id);
            if choice.is_none() && reason.is_none() {
                return true;
            }
            let answer = choice
                .and_then(|(_, a)| a.as_ref())
                .map(|a| encode_elicitation_answers(&item.items, a));
            let valid = answer.is_some()
                && reason.is_none()
                && !closing
                && !failed
                && !cancel.load(Ordering::Acquire)
                && Instant::now() < item.deadline;
            if answer.is_some() && !valid && reason.is_none() {
                reason = Some(LOST);
            }
            let payload = if valid {
                json!({"action":"accept","content":answer})
            } else {
                json!({"action":"decline"})
            };
            failed |= conn.respond(&item.rpc_id, payload).is_err();
            if let (Some(close), Some(id)) = (&host.closed, &item.request_id) {
                close(id.clone(), valid && !failed);
            }
            false
        });
    }
    if failed {
        return Err(AcpError::Closed);
    }
    Ok(reason)
}

#[cfg(test)]
impl PermissionHost {
    pub(crate) fn poll(&mut self, conn: &mut dyn Rpc, expire: bool) -> Result<(), AcpError> {
        flush_worker_requests(
            conn,
            Some(self),
            None,
            &AtomicBool::new(false),
            expire,
            &mut |_| {},
        )
        .map(|_| ())
    }
}

fn encode_elicitation_answers(items: &[QuestionItem], answers: &[QuestionAnswer]) -> Value {
    let mut map = Map::new();
    for item in items {
        let Some(ans) = answers.iter().find(|a| a.key == item.key) else {
            continue;
        };
        let field_key = item.provider_id.as_deref().unwrap_or(&item.key).to_owned();
        if item.multiple {
            let mut vals = ans.selected.clone();
            if let Some(text) = ans.text.as_deref().filter(|t| !t.trim().is_empty()) {
                vals.push(text.to_owned());
            }
            map.insert(field_key, json!(vals));
        } else if let Some(selected) = ans.selected.first() {
            map.insert(field_key, json!(selected));
            if let Some(text) = ans.text.as_deref().filter(|t| !t.trim().is_empty()) {
                map.insert(format!("{}_custom", item.key), json!(text));
            }
        } else if let Some(text) = ans.text.as_deref() {
            map.insert(field_key, json!(text));
        }
    }
    Value::Object(map)
}

fn requires_human(prompt: &str) -> bool {
    let prompt = prompt.to_ascii_lowercase();
    [
        "需要人工",
        "必须由你",
        "手动登录",
        "需要你登录",
        "本人操作",
        "额外授权",
        "用户独占",
        "human required",
        "manual sign-in",
        "additional authorization",
    ]
    .iter()
    .any(|word| prompt.contains(word))
}

#[cfg(test)]
#[path = "../../tests/unit/worker_request_tests.rs"]
mod tests;
