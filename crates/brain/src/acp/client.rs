//! 一个 ACP 会话：握手、创建会话、发 prompt，并处理期间的权限请求。

use super::antigravity_config::AcpSessionRole;
use super::client_types::SessionLink;
use super::handshake::handshake_role;
use super::hub::Port;
use super::permission;
use super::staff_shell::{managed_brain_skill_dir, StaffSandboxPolicy};
use super::trace::{classify_update, Merger, TraceItem};
use super::wire::{Connection, Incoming, Rpc};
use super::worker_hosts::{PermissionHost, WorkerPermissionPolicy, WorkspaceQuestionHost};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub use super::client_types::{AcpError, SessionOptions};

type Observer = Box<dyn FnMut(&Value) + Send>;

pub struct AcpSession {
    request_stop: Option<&'static str>,
    observer: Option<Observer>,
    conn: SessionLink,
    session_id: String,
    /// `session/new` 的回复，用来读出可选的模型。
    created: Value,
    questions: Option<super::questions::QuestionHost>,
    workspace_questions: Option<WorkspaceQuestionHost>,
    permission_host: Option<PermissionHost>,
    cwd: PathBuf,
    staff_sandbox: Option<StaffSandboxPolicy>,
    worker_permission: Option<WorkerPermissionPolicy>,
    brain_skill_dir: Option<PathBuf>,
    deny_all_permissions: bool,
    keep_alive_on_cancel: bool,
    kind: crate::backend::BackendKind,
    /// 被取消或超时的上一轮 prompt：它的响应和尾部通知还没排干。
    stale_prompt: Option<u64>,
}

impl AcpSession {
    pub fn start(options: &SessionOptions) -> Result<Self, AcpError> {
        Self::start_cancellable(options, &AtomicBool::new(false))
    }

    pub fn start_cancellable(
        options: &SessionOptions,
        cancel: &AtomicBool,
    ) -> Result<Self, AcpError> {
        Self::start_with_questions(options, cancel, false)
    }

    pub fn start_staff_cancellable(
        options: &SessionOptions,
        cancel: &AtomicBool,
    ) -> Result<Self, AcpError> {
        Self::start_with_questions(options, cancel, true)
    }

    /// 事项回合只使用宿主明确给出的沙盒，不继承工作空间的全权限或技能目录。
    pub fn start_workspace_staff_cancellable(
        options: &SessionOptions,
        cancel: &AtomicBool,
    ) -> Result<Self, AcpError> {
        Self::start_owned(
            options,
            AcpSessionRole::for_workspace_turn(options),
            cancel,
            options.staff_sandbox.clone(),
            None,
            None,
            false,
        )
    }

    /// 启动推进图唯一 ACP MapWorker：独立 `norma-worker` 角色、分级权限策略与保活取消。
    pub fn start_map_worker_cancellable(
        options: &SessionOptions,
        policy: WorkerPermissionPolicy,
        cancel: &AtomicBool,
    ) -> Result<Self, AcpError> {
        Self::start_owned(
            options,
            AcpSessionRole::MapWorker,
            cancel,
            None,
            Some(policy),
            managed_brain_skill_dir(options.kind, &options.env),
            true,
        )
    }

    fn start_with_questions(
        options: &SessionOptions,
        cancel: &AtomicBool,
        staff: bool,
    ) -> Result<Self, AcpError> {
        Self::start_owned(
            options,
            AcpSessionRole::for_session(staff, options),
            cancel,
            StaffSandboxPolicy::for_session(options),
            None,
            None,
            false,
        )
    }

    fn start_owned(
        options: &SessionOptions,
        role: AcpSessionRole,
        cancel: &AtomicBool,
        staff_sandbox: Option<StaffSandboxPolicy>,
        worker_permission: Option<WorkerPermissionPolicy>,
        brain_skill_dir: Option<PathBuf>,
        keep_alive_on_cancel: bool,
    ) -> Result<Self, AcpError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(AcpError::Cancelled);
        }
        let mut conn = Connection::spawn_with_acp_role(
            &options.program,
            &options.args,
            &options.cwd,
            &options.env,
            options.kind,
            role,
        )
        .map_err(AcpError::Spawn)?;
        let (session_id, created) =
            handshake_role(&mut conn, options, cancel, role, true, &mut || {})?;
        Ok(Self {
            conn: SessionLink::Owned(conn),
            session_id,
            created,
            questions: None,
            workspace_questions: None,
            permission_host: None,
            cwd: options.cwd.clone(),
            staff_sandbox,
            worker_permission,
            brain_skill_dir,
            deny_all_permissions: options.deny_all_permissions,
            keep_alive_on_cancel,
            kind: options.kind,
            stale_prompt: None,
            request_stop: None,
            observer: None,
        })
    }

    pub(crate) fn from_shared(
        port: Port,
        session_id: String,
        created: Value,
        cwd: PathBuf,
        staff_sandbox: Option<StaffSandboxPolicy>,
        deny_all_permissions: bool,
        kind: crate::backend::BackendKind,
    ) -> Self {
        Self {
            conn: SessionLink::Shared(port),
            session_id,
            created,
            questions: None,
            workspace_questions: None,
            permission_host: None,
            cwd,
            staff_sandbox,
            worker_permission: None,
            brain_skill_dir: None,
            deny_all_permissions,
            keep_alive_on_cancel: true,
            kind,
            stale_prompt: None,
            request_stop: None,
            observer: None,
        }
    }

    pub fn set_workspace_question_host(&mut self, host: Option<WorkspaceQuestionHost>) {
        self.workspace_questions = host;
    }

    pub fn request_stop(&self) -> Option<&'static str> {
        self.request_stop
    }

    pub fn observe_updates(&mut self, observer: Option<Observer>) {
        self.observer = observer;
    }

    pub fn set_permission_host(&mut self, host: Option<PermissionHost>) {
        self.permission_host =
            host.filter(|_| self.worker_permission.is_some() && !self.deny_all_permissions);
    }

    pub fn terminate(&mut self) {
        if let SessionLink::Owned(conn) = &mut self.conn {
            let _ = conn.notify("session/cancel", json!({"sessionId": self.session_id}));
            conn.kill();
        }
    }

    pub(crate) fn is_shared(&self) -> bool {
        matches!(self.conn, SessionLink::Shared(_))
    }

    pub fn set_question_host(&mut self, host: Option<super::questions::QuestionHost>) {
        self.questions = host;
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// 这个会话里可选的模型。
    pub fn model_choices(&self) -> Vec<crate::backend::ModelChoice> {
        crate::backend::model_choices(&self.created)
    }

    pub(crate) fn created_payload(&self) -> &Value {
        &self.created
    }

    pub(crate) fn set_config_option(
        &mut self,
        config_id: &str,
        value: &str,
        timeout: Duration,
    ) -> Result<Value, AcpError> {
        let cancel = AtomicBool::new(false);
        super::handshake::call(
            &mut self.conn,
            "session/set_config_option",
            json!({"sessionId": self.session_id, "configId": config_id, "value": value}),
            Instant::now() + timeout,
            &cancel,
        )
    }

    /// 每轮收包时先给一次空回调，静默期也能按时发布最后一条可见活动。
    pub fn prompt_ticked(
        &mut self,
        text: &str,
        images: &[super::content::PromptImage],
        cancel: &AtomicBool,
        timeout: Option<Duration>,
        sink: &mut dyn FnMut(TraceItem),
        progress: &mut dyn FnMut(Option<&TraceItem>),
    ) -> Result<String, AcpError> {
        self.drain_stale()?;
        self.request_stop = None;
        let started = Instant::now();
        let mut sent: Option<u64> = None;
        let staff_gate = self.staff_sandbox.clone();
        let worker_gate = self.worker_permission.clone();
        let deny_all = self.deny_all_permissions;
        let mut merger = Merger::default();
        let mut stop_reason = None;
        let mut system_error = false;
        let result = (|| {
            if cancel.load(Ordering::Relaxed) {
                self.abort();
                return Err(AcpError::Cancelled);
            }
            let id = self
                .conn
                .send_request(
                    "session/prompt",
                    super::content::session_prompt(&self.session_id, text, images),
                )
                .map_err(|_| AcpError::Closed)?;
            sent = Some(id);
            let mut deadline = timeout.map(|limit| Instant::now() + limit);
            let mut tick = Instant::now();
            let mut reply = String::new();
            loop {
                let now = Instant::now();
                let waiting_user = self.questions.as_ref().is_some_and(|q| q.waiting())
                    || self
                        .workspace_questions
                        .as_ref()
                        .is_some_and(|q| q.waiting())
                    || self.permission_host.as_ref().is_some_and(|p| p.waiting());
                if waiting_user {
                    if let Some(deadline) = deadline.as_mut() {
                        *deadline += now.duration_since(tick);
                    }
                }
                if let Some(questions) = &mut self.questions {
                    questions.poll(&mut self.conn, false)?;
                }
                if let Some(reason) = super::worker_hosts::flush_worker_requests(
                    &mut self.conn,
                    self.permission_host.as_mut(),
                    self.workspace_questions.as_mut(),
                    cancel,
                    false,
                    sink,
                )? {
                    // 给适配器短时间读完拒绝并关闭本轮，其间不得再调用工具。
                    self.request_stop = Some(reason);
                    deadline = Some(Instant::now() + Duration::from_millis(450));
                }
                tick = now;
                if cancel.load(Ordering::Relaxed) {
                    self.abort();
                    return Err(AcpError::Cancelled);
                }
                if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                    self.abort();
                    return Err(AcpError::Timeout);
                }
                progress(None);
                let incoming = match self.conn.recv(Duration::from_millis(100)) {
                    Ok(incoming) => incoming,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => return Err(AcpError::Closed),
                };
                if cancel.load(Ordering::Relaxed) {
                    self.abort();
                    return Err(AcpError::Cancelled);
                }
                let received_at = Instant::now();
                if self
                    .questions
                    .as_ref()
                    .is_some_and(|questions| questions.waiting())
                {
                    if let Some(deadline) = deadline.as_mut() {
                        *deadline += received_at.duration_since(tick);
                    }
                    tick = received_at;
                }
                if deadline.is_some_and(|deadline| received_at >= deadline) {
                    self.abort();
                    return Err(AcpError::Timeout);
                }
                match incoming {
                    Incoming::Response { id: rid, result } if rid == id => {
                        let stop = result
                            .as_ref()
                            .ok()
                            .and_then(|value| value["stopReason"].as_str())
                            .unwrap_or("error");
                        stop_reason = Some(if system_error { "error" } else { stop }.to_owned());
                        if stop == "cancelled" {
                            return Err(AcpError::Cancelled);
                        }
                        if system_error {
                            return Err(AcpError::Transient(reply.trim().to_owned()));
                        }
                        return result
                            .map(|_| reply)
                            .map_err(|e| AcpError::Remote(e.to_string()));
                    }
                    Incoming::Notification { method, params } if method == "session/update" => {
                        if params["sessionId"]
                            .as_str()
                            .is_some_and(|id| id != self.session_id)
                            || (self.observer.is_some() && params["sessionId"].as_str().is_none())
                        {
                            continue;
                        }
                        let update = &params["update"];
                        if let Some(observe) = &mut self.observer {
                            observe(update);
                        }
                        if update["_meta"]["codex"]["threadStatus"]["type"] == "systemError" {
                            system_error = true;
                        }
                        if update["sessionUpdate"] == "agent_message_chunk" {
                            reply.push_str(update["content"]["text"].as_str().unwrap_or_default());
                        }
                        if let Some(item) = classify_update(update) {
                            progress(Some(&item));
                            for out in merger.push(item) {
                                sink(out);
                            }
                        }
                    }
                    Incoming::Request { id, method, params } => {
                        if let Some(item) = merger.flush() {
                            sink(item);
                        }
                        if self.request_stop.is_some()
                            || (worker_gate.is_some()
                                && method == "session/request_permission"
                                && params["sessionId"].as_str().is_none())
                            || params["sessionId"]
                                .as_str()
                                .is_some_and(|sid| sid != self.session_id)
                        {
                            let _ = self.conn.respond_error(&id, -32000, "stale session");
                            continue;
                        }
                        if method == "elicitation/create" {
                            if let Some(wq) = &mut self.workspace_questions {
                                if wq.open(&id, &params) {
                                    continue;
                                }
                            }
                            if let Some(questions) = &mut self.questions {
                                if questions.open(&id, &params)? {
                                    continue;
                                }
                            }
                        }
                        permission::answer(
                            &mut self.conn,
                            &id,
                            &method,
                            &params,
                            permission::PermissionCtx {
                                cancel,
                                staff: staff_gate.as_ref(),
                                worker: worker_gate.as_ref(),
                                permission_host: self.permission_host.as_mut(),
                                questions: self.workspace_questions.as_mut(),
                                stop: &mut self.request_stop,
                                cwd: &self.cwd,
                                deny_all,
                                backend: self.kind,
                                brain_skill_dir: self.brain_skill_dir.as_deref(),
                            },
                            &mut |item| {
                                progress(Some(&item));
                                sink(item);
                            },
                        )?;
                        if self.request_stop.is_some() {
                            deadline = Some(Instant::now() + Duration::from_millis(450));
                        }
                    }
                    _ => {}
                }
            }
        })();
        if (self.is_shared() || self.keep_alive_on_cancel)
            && stop_reason.is_none()
            && matches!(result, Err(AcpError::Cancelled | AcpError::Timeout))
        {
            self.stale_prompt = sent;
        }
        if let Some(questions) = &mut self.questions {
            questions.poll(&mut self.conn, true)?;
        }
        let close = super::worker_hosts::flush_worker_requests(
            &mut self.conn,
            self.permission_host.as_mut(),
            self.workspace_questions.as_mut(),
            cancel,
            true,
            sink,
        )?;
        self.request_stop = self.request_stop.or(close);
        if let Some(item) = merger.flush() {
            sink(item);
        }
        let stop = match &result {
            Err(AcpError::Cancelled) => "cancelled",
            Err(AcpError::Timeout) => "timeout",
            _ => stop_reason.as_deref().unwrap_or("error"),
        };
        sink(TraceItem::turn_end(
            stop,
            started.elapsed().as_millis() as u64,
        ));
        result
    }

    /// 上一轮被取消后，等它的响应回来，丢掉尾部通知，并拒绝它遗留的权限请求；
    /// 否则这些尾巴会串进下一轮的回复。排不干说明适配器卡住了，让上层重建会话。
    fn drain_stale(&mut self) -> Result<(), AcpError> {
        let Some(old) = self.stale_prompt.take() else {
            return Ok(());
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match self.conn.recv(Duration::from_millis(100)) {
                Ok(Incoming::Response { id, .. }) if id == old => return Ok(()),
                Ok(Incoming::Request { id, .. }) => {
                    let _ = self.conn.respond_error(&id, -32000, "cancelled");
                }
                Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return Err(AcpError::Closed),
            }
        }
        Err(AcpError::Closed)
    }

    fn abort(&mut self) {
        self.conn.abort(&self.session_id, self.keep_alive_on_cancel);
    }
}

pub use super::discover::discover_models;
