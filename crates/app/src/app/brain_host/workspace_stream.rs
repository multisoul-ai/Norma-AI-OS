//! 工作空间单会话 ACP 流式追踪事件转换与局部时间戳格式化。

use brain::acp::trace::{TraceItem, TraceKind};
use norma::protocol::{step_title_at, PlanItem, StaffPart, StaffReply, StepStatus, StepTitle};
use std::collections::HashMap;
use std::time::Instant;

pub(super) enum WorkspaceStreamDelta {
    Text(String),
    ClearText,
    Plan(Vec<PlanItem>),
    Step {
        id: String,
        title: Option<StepTitle>,
        status: Option<StepStatus>,
        elapsed_ms: Option<u64>,
    },
}

pub(super) fn trace_to_stream_delta(
    item: &TraceItem,
    steps: &mut HashMap<String, Instant>,
) -> Option<WorkspaceStreamDelta> {
    match item.kind {
        TraceKind::Reply => {
            if item.text.is_empty() {
                None
            } else {
                Some(WorkspaceStreamDelta::Text(item.text.clone()))
            }
        }
        TraceKind::Prompt => Some(WorkspaceStreamDelta::ClearText),
        TraceKind::Plan => {
            let items: Vec<PlanItem> = item
                .text
                .lines()
                .filter_map(|line| {
                    let (status, text) = line.strip_prefix('[')?.split_once("] ")?;
                    Some(PlanItem {
                        status: status.into(),
                        text: text.into(),
                    })
                })
                .collect();
            Some(WorkspaceStreamDelta::Plan(items))
        }
        TraceKind::ToolCall | TraceKind::ToolResult | TraceKind::Permission => {
            let meta = item.tool.as_deref()?;
            let first_seen = !steps.contains_key(&meta.id);
            let started = *steps.entry(meta.id.clone()).or_insert_with(Instant::now);
            let status = match meta.status.as_deref() {
                Some("denied") => Some(StepStatus::Denied),
                Some("completed") => Some(StepStatus::Completed),
                Some("failed") => Some(StepStatus::Failed),
                _ => None,
            };
            let finished = status.is_some();
            let informative = meta.name.is_some() || meta.input.is_some() || meta.path.is_some();
            let title =
                (informative && (item.kind != TraceKind::Permission || first_seen)).then(|| {
                    step_title_at(
                        meta.name.as_deref(),
                        meta.input.as_deref(),
                        meta.path.as_deref(),
                    )
                });
            let elapsed_ms = finished.then(|| started.elapsed().as_millis() as u64);
            Some(WorkspaceStreamDelta::Step {
                id: meta.id.clone(),
                title,
                status,
                elapsed_ms,
            })
        }
        _ => None,
    }
}

pub(super) fn apply_stream_delta(reply: &mut StaffReply, delta: WorkspaceStreamDelta) {
    match delta {
        WorkspaceStreamDelta::Text(text) => reply.push_text(&text),
        WorkspaceStreamDelta::ClearText => reply.clear_text(),
        WorkspaceStreamDelta::Plan(items) => reply.set_plan(items),
        WorkspaceStreamDelta::Step {
            id,
            title,
            status,
            elapsed_ms,
        } => reply.upsert_step(&id, title, status, elapsed_ms),
    }
}

/// 判定空白回合是否由权限拒绝或步骤失败中断：仅当无正文、无卡片/计划、无已完成步骤时返回对应提示。
pub(super) fn empty_failed_turn_error(
    reply: &StaffReply,
    final_text: &str,
) -> Option<ui::i18n::LocalizedText> {
    if !reply.text().trim().is_empty() || !final_text.trim().is_empty() {
        return None;
    }
    let has_content = reply.parts.iter().any(|part| match part {
        StaffPart::Plan(items) => !items.is_empty(),
        StaffPart::Proposal(_) | StaffPart::Question(_) | StaffPart::MapUpdate(_) => true,
        StaffPart::Text(_) | StaffPart::Step { .. } => false,
    });
    if has_content {
        return None;
    }
    let mut saw_denied = false;
    let mut saw_failed = false;
    for part in &reply.parts {
        if let StaffPart::Step { status, .. } = part {
            match status {
                StepStatus::Completed => return None,
                StepStatus::Denied => saw_denied = true,
                StepStatus::Failed => saw_failed = true,
                StepStatus::Running | StepStatus::Interrupted => {}
            }
        }
    }
    if saw_denied {
        Some(ui::i18n::message("staff.turn_denied_interrupted", &[]))
    } else if saw_failed {
        Some(ui::i18n::message("staff.response_failed", &[]))
    } else {
        None
    }
}

/// 将 Unix 毫秒时间戳格式化为本地 `HH:MM`。
pub(crate) fn format_hhmm(at_ms: i64) -> String {
    let secs = (at_ms / 1000) + super::local_offset_secs(at_ms);
    let day_secs = secs.rem_euclid(86_400);
    let hour = day_secs / 3_600;
    let minute = (day_secs % 3_600) / 60;
    format!("{hour:02}:{minute:02}")
}

impl super::MultisoulApp {
    /// 达到增量摘要步长后在后台拉起独立无权限摘要器（不跟随工作空间高阶模型覆写）。
    pub(super) fn maybe_spawn_workspace_summarizer(
        &mut self,
        ws_id: String,
        backend: brain::Backend,
        sandbox_dir: std::path::PathBuf,
        base_env: Vec<(String, String)>,
        cx: &mut gpui::Context<Self>,
    ) {
        use brain::lane::summarizer::{
            run_incremental_summary, should_summarize, summarizer_session_options,
            DEFAULT_SUMMARY_STRIDE,
        };
        use brain::session_store::segments;
        use std::sync::{atomic::AtomicBool, Arc};
        use std::time::Duration;

        if self.staff.ws.summarizing {
            return;
        }
        let Some(meta) = self.staff.ws.session_meta.clone() else {
            return;
        };
        if !should_summarize(&meta, DEFAULT_SUMMARY_STRIDE) {
            return;
        }
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.staff.ws.summarizing = true;
        self.staff.ws.summary_cancel = Some(cancel.clone());
        let opts = summarizer_session_options(&backend, None, sandbox_dir, &base_env);
        let watermark = meta.summary_watermark_seq;
        let existing = meta.memory_summary.clone();
        let expected_session_id = meta.session_id.clone();
        let epoch = self.staff.ws.slash.conversation_epoch;
        let bg_ws = ws_id.clone();
        let work = cx.background_executor().spawn(async move {
            let dir = store.workspace_dir(&bg_ws);
            let delta = segments::read_after_seq(&dir, watermark).ok()?;
            let (summary, new_watermark) =
                run_incremental_summary(&opts, &existing, &delta, &cancel, Duration::from_secs(45))
                    .ok()??;
            store
                .save_summary_if_session(&bg_ws, &expected_session_id, summary, new_watermark)
                .ok()?
        });
        cx.spawn(async move |app, cx| {
            let updated = work.await;
            let _ = app.update(cx, |app, cx| {
                if app.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str())
                    && app.staff.ws.slash.conversation_epoch == epoch
                {
                    app.staff.ws.summarizing = false;
                    app.staff.ws.summary_cancel = None;
                    if let Some(saved) = updated {
                        if let Some(meta) = app.staff.ws.session_meta.as_mut() {
                            meta.memory_summary = saved.memory_summary;
                            meta.summary_watermark_seq = saved.summary_watermark_seq;
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/workspace_stream_tests.rs"]
mod tests;
