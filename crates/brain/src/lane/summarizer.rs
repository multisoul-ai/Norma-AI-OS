//! 独立后台长会话摘要器：无工具、无 token、权限全拒绝，绕过 `StaffPool` 独立运行，按 `summary_watermark_seq` 增量推进。

use crate::acp::client::{AcpError, AcpSession, SessionOptions};
use crate::backend::{self, Backend};
use crate::session_store::segments::SessionMessageRecord;
use crate::session_store::StaffSessionMeta;
use crate::staff::gate::staff_env;
use norma::protocol::TaskMessage;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// 默认每累积 24 条未摘要消息触发一次增量后台摘要。
pub const DEFAULT_SUMMARY_STRIDE: u64 = 24;

pub fn should_summarize(meta: &StaffSessionMeta, stride: u64) -> bool {
    meta.last_message_seq
        .saturating_sub(meta.summary_watermark_seq)
        >= stride.max(1)
}

/// 构造无工具、无 token、权限全拒绝的摘要器 `SessionOptions`（绝不接触 `StaffPool` 与幕僚 token）。
pub fn summarizer_session_options(
    backend: &Backend,
    model: Option<String>,
    sandbox_dir: PathBuf,
    base_env: &[(String, String)],
) -> SessionOptions {
    SessionOptions {
        kind: backend.kind,
        program: backend.program.clone(),
        args: backend.args.clone(),
        cwd: sandbox_dir,
        // 强制剔除 NORMA_BRAIN_TOKEN，且不发任何新 token。
        env: staff_env(base_env, None),
        meta: backend::session_meta(backend.kind, model.as_deref(), false),
        mode: backend::session_mode(backend.kind).map(str::to_string),
        model,
        effort: backend::effort_for(backend.kind, backend::Strategy::Speed, false)
            .map(str::to_string),
        effort_config_id: None,
        strict_model: false,
        strict_effort: false,
        handshake_timeout: Duration::from_secs(45),
        staff_shell: None,
        staff_sandbox: None,
        deny_all_permissions: true,
    }
}

/// 生成增量摘要提示词：只压缩 `seq > watermark` 的用户与幕僚正文。
pub fn build_summary_prompt(existing_summary: &str, records: &[SessionMessageRecord]) -> String {
    let mut transcript = String::new();
    for rec in records {
        match &rec.message {
            TaskMessage::User { text } => {
                transcript.push_str(&format!("[#{} 用户] {}\n", rec.seq, text.trim()));
            }
            TaskMessage::Staff(reply) if !reply.is_running() => {
                let text = reply.text();
                if !text.trim().is_empty() {
                    transcript.push_str(&format!("[#{} 幕僚] {}\n", rec.seq, text.trim()));
                }
            }
            _ => {}
        }
    }
    format!(
        "请把下面工作空间常驻幕僚对话浓缩为简洁的长期记忆摘要（纯文本，<= 600 字）。\
保留：已拍板的架构/产品结论、用户明确偏好、关键项目约定、长期未完成事项与踩坑教训；\
丢弃：寒暄、临时调试过程、重复确认。严禁调用任何工具。\n\n\
## 既有摘要\n{}\n\n\
## 新增对话片段\n{}",
        if existing_summary.trim().is_empty() {
            "（无）"
        } else {
            existing_summary.trim()
        },
        transcript
    )
}

/// 在后台线程中执行一次独立无权限 ACP 摘要；返回 `(新摘要, 新 watermark_seq)`。
pub fn run_incremental_summary(
    options: &SessionOptions,
    existing_summary: &str,
    records: &[SessionMessageRecord],
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<Option<(String, u64)>, AcpError> {
    let Some(max_seq) = records.iter().map(|r| r.seq).max() else {
        return Ok(None);
    };
    let prompt = build_summary_prompt(existing_summary, records);
    let mut session = AcpSession::start_cancellable(options, cancel)?;
    let reply = session.prompt(&prompt, cancel, timeout, &mut |_| {})?;
    let trimmed = reply.trim().to_owned();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Ok(Some((trimmed, max_seq)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::BackendKind;

    /// 场景：后台摘要会话必须彻底无 token、无沙盒写权限且 `deny_all_permissions == true`。
    /// 数据构造：带有主大脑 `NORMA_BRAIN_TOKEN` 的基础环境与默认后端配置。
    /// 预期结果：
    ///   - 正断言：`deny_all_permissions` 为 true，`staff_shell` 与 `staff_sandbox` 均为 None，摘要提示包含既有摘要与新消息；
    ///   - 负断言：`env` 中不得保留任何 `NORMA_BRAIN_TOKEN`。
    #[test]
    fn summarizer_options_strip_tokens_and_deny_all_permissions() {
        let backend = Backend {
            kind: BackendKind::ClaudeCode,
            program: PathBuf::from("/usr/bin/true"),
            args: vec![],
        };
        let env = vec![
            ("PATH".into(), "/bin".into()),
            ("NORMA_BRAIN_TOKEN".into(), "secret-main-token".into()),
        ];
        let opts = summarizer_session_options(&backend, None, PathBuf::from("/tmp/sandbox"), &env);
        assert!(
            opts.deny_all_permissions,
            "摘要会话必须拒绝一切工具权限请求"
        );
        assert!(opts.staff_shell.is_none(), "摘要会话不配发 norma CLI");
        assert!(opts.staff_sandbox.is_none(), "摘要会话不配发沙盒写策略");
        assert!(
            opts.env.iter().all(|(k, _)| k != "NORMA_BRAIN_TOKEN"),
            "摘要会话严禁携带任何大脑 token"
        );
        let prompt = build_summary_prompt(
            "旧摘要：用单会话",
            &[SessionMessageRecord {
                seq: 10,
                at_ms: 100,
                message: TaskMessage::User {
                    text: "确认知识地图用提示词驱动".into(),
                },
                intent: None,
                area_id: None,
            }],
        );
        assert!(prompt.contains("旧摘要：用单会话"), "应保留既有摘要");
        assert!(
            prompt.contains("确认知识地图用提示词驱动"),
            "应包含新增对话片段"
        );
    }
}
