//! 工作空间级 ACP 审批 Host（`PermissionHost`）与提问 Host（`WorkspaceQuestionHost`）：
//! 支持将用户真实的审批决定与表单回答原路回传给挂起的 ACP 请求，替代旧版直接 `decline` 的行为。

pub use super::worker_policy::{WorkerPermissionDecision, WorkerPermissionPolicy};

use super::client::AcpError;
use super::questions::parse_form;
use super::wire::Rpc;
use norma::protocol::{QuestionAnswer, QuestionItem};
use serde_json::{json, Map, Value};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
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

struct PendingPermission {
    rpc_id: Value,
    allow_option: Option<String>,
    reject_option: Option<String>,
    rx: Receiver<WorkerPermissionReply>,
    deadline: Instant,
}

/// 将目录外/高危 ACP 权限请求挂起转发至幕僚聊天流，收到用户点击后回传真实 JSON-RPC 结果。
pub struct PermissionHost {
    map_id: String,
    broker: PermissionBroker,
    pending: Vec<PendingPermission>,
}

impl PermissionHost {
    pub fn new(map_id: impl Into<String>, broker: PermissionBroker) -> Self {
        Self {
            map_id: map_id.into(),
            broker,
            pending: Vec::new(),
        }
    }

    pub(crate) fn open(
        &mut self,
        rpc_id: &Value,
        params: &Value,
        tool: &str,
        summary: &str,
        reason: &str,
    ) {
        let req_id = format!("perm-{}", uuid::Uuid::new_v4().simple());
        let rx = (self.broker)(WorkerPermissionRequest {
            request_id: req_id,
            map_id: self.map_id.clone(),
            tool: tool.to_owned(),
            summary: summary.to_owned(),
            reason: reason.to_owned(),
        });
        let allow_option = pick_option_id(params, &["allow_once", "allow_always"]);
        let reject_option = pick_option_id(params, &["reject_once", "reject_always"]);
        self.pending.push(PendingPermission {
            rpc_id: rpc_id.clone(),
            allow_option,
            reject_option,
            rx,
            deadline: Instant::now() + HOST_WAIT_TIMEOUT,
        });
    }

    pub(crate) fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(crate) fn poll(&mut self, conn: &mut dyn Rpc, expire: bool) -> Result<(), AcpError> {
        let mut idx = 0;
        while idx < self.pending.len() {
            let decision = match self.pending[idx].rx.try_recv() {
                Ok(reply) => Some(reply.allowed),
                Err(TryRecvError::Disconnected) => Some(false),
                Err(TryRecvError::Empty)
                    if expire || Instant::now() >= self.pending[idx].deadline =>
                {
                    Some(false)
                }
                Err(TryRecvError::Empty) => None,
            };
            let Some(allowed) = decision else {
                idx += 1;
                continue;
            };
            let item = self.pending.remove(idx);
            let outcome = if allowed {
                match item.allow_option {
                    Some(opt) => json!({"outcome": "selected", "optionId": opt}),
                    None => json!({"outcome": "cancelled"}),
                }
            } else {
                match item.reject_option {
                    Some(opt) => json!({"outcome": "selected", "optionId": opt}),
                    None => json!({"outcome": "cancelled"}),
                }
            };
            let _ = conn.respond(&item.rpc_id, json!({"outcome": outcome}));
        }
        Ok(())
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
    rpc_id: Value,
    items: Vec<QuestionItem>,
    rx: Receiver<WorkerQuestionReply>,
    deadline: Instant,
}

/// 工作空间级 ACP 原生提问 Host：将用户真实回答序列化为 `accept` + `content` 原路回传给挂起工具。
pub struct WorkspaceQuestionHost {
    map_id: String,
    broker: WorkspaceQuestionBroker,
    pending: Vec<PendingWorkspaceQuestion>,
}

impl WorkspaceQuestionHost {
    pub fn new(map_id: impl Into<String>, broker: WorkspaceQuestionBroker) -> Self {
        Self {
            map_id: map_id.into(),
            broker,
            pending: Vec::new(),
        }
    }

    pub(crate) fn open(&mut self, rpc_id: &Value, params: &Value) -> bool {
        let Some(items) = parse_form(params) else {
            return false;
        };
        let question_id = format!("wq-{}", uuid::Uuid::new_v4().simple());
        let rx = (self.broker)(WorkerQuestionRequest {
            question_id,
            map_id: self.map_id.clone(),
            items: items.clone(),
        });
        self.pending.push(PendingWorkspaceQuestion {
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

    pub(crate) fn poll(&mut self, conn: &mut dyn Rpc, expire: bool) -> Result<(), AcpError> {
        let mut idx = 0;
        while idx < self.pending.len() {
            let reply = match self.pending[idx].rx.try_recv() {
                Ok(reply) => Some(reply.answers),
                Err(TryRecvError::Disconnected) => Some(None),
                Err(TryRecvError::Empty)
                    if expire || Instant::now() >= self.pending[idx].deadline =>
                {
                    Some(None)
                }
                Err(TryRecvError::Empty) => None,
            };
            let Some(answers) = reply else {
                idx += 1;
                continue;
            };
            let item = self.pending.remove(idx);
            let payload = match answers {
                Some(answers) => json!({
                    "action": "accept",
                    "content": encode_elicitation_answers(&item.items, &answers),
                }),
                None => json!({"action": "decline"}),
            };
            let _ = conn.respond(&item.rpc_id, payload);
        }
        Ok(())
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

fn pick_option_id(params: &Value, kinds: &[&str]) -> Option<String> {
    let options = params["options"].as_array()?;
    kinds.iter().find_map(|wanted| {
        options.iter().find_map(|opt| {
            (opt["kind"] == *wanted)
                .then(|| opt["optionId"].as_str().map(str::to_owned))
                .flatten()
        })
    })
}
