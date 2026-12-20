//! 工作空间单会话 ACP 流式追踪事件转换与局部时间戳格式化。

use brain::acp::trace::{TraceItem, TraceKind};
use norma::protocol::{step_title_at, PlanItem, StaffReply, StepStatus, StepTitle};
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

/// 将 Unix 毫秒时间戳格式化为本地 `HH:MM`。
pub(crate) fn format_hhmm(at_ms: i64) -> String {
    let secs = (at_ms / 1000) + super::local_offset_secs(at_ms);
    let day_secs = secs.rem_euclid(86_400);
    let hour = day_secs / 3_600;
    let minute = (day_secs % 3_600) / 60;
    format!("{hour:02}:{minute:02}")
}
