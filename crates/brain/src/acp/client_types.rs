//! ACP 会话错误、选项与连接抽象（从 `client.rs` 拆出以保持单文件 ≤ 500 行）。

use super::hub::Port;
use super::staff_shell::StaffSandboxPolicy;
use super::wire::{Connection, Incoming, Rpc};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum AcpError {
    #[error("无法启动适配器：{0}")]
    Spawn(std::io::Error),
    #[error("适配器已退出")]
    Closed,
    #[error("适配器返回错误：{0}")]
    Remote(String),
    #[error("等待适配器超时")]
    Timeout,
    #[error("已取消")]
    Cancelled,
    /// 后端报告线程处于 systemError（如 429 限流）：这一轮没有真正完成，值得重试。
    #[error("后端临时故障：{0}")]
    Transient(String),
    /// 显式指定的会话配置（模型或推理强度）被后端拒绝。
    #[error("配置 {config_id}={value} 被后端拒绝：{reason}")]
    ConfigRejected {
        config_id: String,
        value: String,
        reason: String,
    },
}

#[derive(Clone, Debug)]
pub struct SessionOptions {
    pub kind: crate::backend::BackendKind,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    /// 放进 `session/new` 的 `_meta`，用于锁定权限模式和禁用写工具。
    pub meta: Option<Value>,
    pub mode: Option<String>,
    /// 建好会话后再用 `session/set_config_option` 切一次模型：适配器会让用户自己的
    /// Claude Code 设置覆盖 `_meta` 里的模型。
    pub model: Option<String>,
    /// Codex（reasoning_effort）与 Antigravity（thought_level）的推理/思考强度。
    pub effort: Option<String>,
    /// 显式指定强度配置项的 ACP `configId`；为 `None` 时按后端默认推断。
    pub effort_config_id: Option<String>,
    /// 为 `true` 时，`session/set_config_option("model", ...)` 失败将中止握手并显式报错。
    pub strict_model: bool,
    /// 为 `true` 时，强度配置 `session/set_config_option` 失败将中止握手并显式报错。
    pub strict_effort: bool,
    pub handshake_timeout: Duration,
    /// 幕僚会话才设置。有值时权限回调只放行这个绝对路径下的 `norma brain`。
    pub staff_shell: Option<PathBuf>,
    /// 工作空间级常驻幕僚沙盒策略（多项目根目录 + `sandbox/.tmp-*.json` + D32 只读检索白名单）。
    pub staff_sandbox: Option<StaffSandboxPolicy>,
    /// 后台摘要等无工具会话设置为 `true`：拒绝一切权限请求。
    pub deny_all_permissions: bool,
}

pub(super) enum SessionLink {
    Owned(Connection),
    Shared(Port),
}

impl Rpc for SessionLink {
    fn send_request(&mut self, method: &str, params: Value) -> std::io::Result<u64> {
        match self {
            Self::Owned(conn) => conn.send_request(method, params),
            Self::Shared(port) => port.send_request(method, params),
        }
    }

    fn respond(&mut self, id: &Value, result: Value) -> std::io::Result<()> {
        match self {
            Self::Owned(conn) => conn.respond(id, result),
            Self::Shared(port) => port.respond(id, result),
        }
    }

    fn respond_error(&mut self, id: &Value, code: i64, message: &str) -> std::io::Result<()> {
        match self {
            Self::Owned(conn) => conn.respond_error(id, code, message),
            Self::Shared(port) => port.respond_error(id, code, message),
        }
    }

    fn recv(&mut self, timeout: Duration) -> Result<Incoming, std::sync::mpsc::RecvTimeoutError> {
        match self {
            Self::Owned(conn) => conn.recv(timeout),
            Self::Shared(port) => port.recv(timeout),
        }
    }
}

impl SessionLink {
    pub(super) fn abort(&mut self, session_id: &str, keep_alive_on_cancel: bool) {
        match self {
            SessionLink::Shared(port) => port.cancel(),
            SessionLink::Owned(conn) if keep_alive_on_cancel => {
                let _ = conn.notify(
                    "session/cancel",
                    serde_json::json!({"sessionId": session_id}),
                );
            }
            SessionLink::Owned(conn) => {
                let _ = conn.notify(
                    "session/cancel",
                    serde_json::json!({"sessionId": session_id}),
                );
                conn.kill();
            }
        }
    }
}

use super::{client::AcpSession, trace::TraceItem};
use std::sync::atomic::AtomicBool;

impl AcpSession {
    /// 发一条 prompt，返回助手的文字回复。期间的权限请求一律放行。
    pub fn prompt(
        &mut self,
        text: &str,
        cancel: &AtomicBool,
        timeout: Duration,
        sink: &mut dyn FnMut(TraceItem),
    ) -> Result<String, AcpError> {
        self.prompt_observed(text, &[], cancel, Some(timeout), sink, &mut |_| {})
    }

    /// Observe raw progress before audit trace coalescing; observations are not persisted replies.
    /// `timeout == None` 时没有截止，只靠适配器结束或 `cancel`。
    pub fn prompt_observed(
        &mut self,
        text: &str,
        images: &[super::content::PromptImage],
        cancel: &AtomicBool,
        timeout: Option<Duration>,
        sink: &mut dyn FnMut(TraceItem),
        progress: &mut dyn FnMut(&TraceItem),
    ) -> Result<String, AcpError> {
        self.prompt_ticked(text, images, cancel, timeout, sink, &mut |tick| {
            if let Some(item) = tick {
                progress(item);
            }
        })
    }
}
