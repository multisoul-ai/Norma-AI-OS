//! 执行流只排版抽屉中可见的变高行。保留最近 40 条的倒序滚动范围。
use super::*;
use gpui::{div, prelude::*, px, rgba, AnyElement, ListAlignment, ListState, Window};
use norma::protocol::MapWorkerTraceKind;
use ui::component::StyledExt;

const TRACE_ROWS: usize = 40;

pub(super) struct TraceList {
    host: gpui::WeakEntity<MultisoulApp>,
    map_id: String,
    newest: Option<u64>,
    state: ListState,
}

fn sync_trace_rows(state: &ListState, count: usize, previous: Option<u64>, newest: Option<u64>) {
    if newest == previous && state.item_count() == count {
        return;
    }
    let added = newest
        .zip(previous)
        .and_then(|(new, old)| new.checked_sub(old));
    if let Some(n) =
        added.filter(|&n| n > 0 && n < count as u64 && state.item_count() + n as usize >= count)
    {
        let pinned = state.logical_scroll_top() == gpui::ListOffset::default();
        state.splice(0..0, n as usize);
        state.splice(count..state.item_count(), 0);
        if pinned {
            state.scroll_to(gpui::ListOffset::default());
        }
    } else {
        state.reset(count);
    }
}

impl Render for TraceList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.map_id.clone();
        self.host
            .update(cx, |app, cx| {
                let rows = app
                    .staff
                    .ws
                    .map_worker_traces
                    .get(&id)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let newest = rows.last().map(|row| row.seq);
                sync_trace_rows(&self.state, rows.len().min(TRACE_ROWS), self.newest, newest);
                self.newest = newest;
                gpui::list(
                    self.state.clone(),
                    cx.processor(move |app, ix, _, _| app.render_map_worker_trace_row(&id, ix)),
                )
                .size_full()
                .into_any_element()
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

impl MultisoulApp {
    pub(super) fn trace_view(&mut self, map_id: &str, cx: &mut Context<Self>) -> Entity<TraceList> {
        if let Some(view) = &self.staff.ws.trace_view {
            if view.read(cx).map_id == map_id {
                return view.clone();
            }
        }
        let host = cx.weak_entity();
        let view = cx.new(|_| TraceList {
            host,
            map_id: map_id.to_owned(),
            newest: None,
            // 预排一屏，确保首行高于视口时仍能滚到下一条。
            state: ListState::new(0, ListAlignment::Top, px(96.)),
        });
        self.staff.ws.trace_view = Some(view.clone());
        view
    }

    pub(crate) fn notify_worker_trace(&self, map_id: &str, cx: &mut Context<Self>) {
        if let Some(view) = &self.staff.ws.trace_view {
            if view.read(cx).map_id == map_id {
                view.update(cx, |_, cx| cx.notify());
                return;
            }
        }
        // 第一条记录到达时，抽屉可能还在显示空态。
        if self.staff.enabled
            && self.staff.ws.map_worker_drawer_open
            && self
                .staff
                .ws
                .focused_map()
                .is_some_and(|map| map.id == map_id)
        {
            cx.notify();
        }
    }

    pub(super) fn render_map_worker_trace_row(&self, map_id: &str, ix: usize) -> AnyElement {
        let Some(entry) = self
            .staff
            .ws
            .map_worker_traces
            .get(map_id)
            .and_then(|rows| {
                rows.len()
                    .checked_sub(ix + 1)
                    .and_then(|index| rows.get(index))
            })
        else {
            return div().into_any_element();
        };
        let theme = self.staff_theme();
        let dot = match entry.kind {
            MapWorkerTraceKind::Thinking => theme.accent_violet,
            MapWorkerTraceKind::Tool => theme.accent_cyan,
            MapWorkerTraceKind::Permission | MapWorkerTraceKind::Question => theme.accent_warm,
            MapWorkerTraceKind::Message => theme.accent,
            MapWorkerTraceKind::TurnEnd => theme.success,
            MapWorkerTraceKind::System => theme.text_tertiary,
        };
        let (title, detail) =
            super::map_worker_copy::trace_copy(entry, ui::i18n::Locale::current());
        let title_label = match title.as_str() {
            "staff.map_worker.allowed" => ui::i18n::text("staff.map_worker.allowed").to_string(),
            "staff.map_worker.once_only" => {
                ui::i18n::text("staff.map_worker.once_only").to_string()
            }
            "staff.map_worker.permission_pending" => {
                ui::i18n::text("staff.map_worker.permission_pending").to_string()
            }
            "staff.map_worker.permission_declined" => {
                ui::i18n::text("staff.map_worker.permission_declined").to_string()
            }
            "staff.map_worker.continuing" => {
                ui::i18n::text("staff.map_worker.continuing").to_string()
            }
            _ => title,
        };
        let has_title = !entry.title.trim().is_empty();
        let has_detail = !entry.detail.trim().is_empty();
        div()
            .w_full()
            .min_w_0()
            .whitespace_normal()
            .pb(px(4.))
            .flex()
            .items_start()
            .gap(px(6.))
            .child(
                div()
                    .mt(px(5.))
                    .size(px(5.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgba(dot)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .when(has_title, |col| {
                        col.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(px(11.))
                                .font_medium()
                                .text_color(rgba(theme.text_primary))
                                .child(title_label),
                        )
                    })
                    .when(has_detail, |col| {
                        col.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(px(10.5))
                                .text_color(rgba(if has_title {
                                    theme.text_secondary
                                } else {
                                    theme.text_primary
                                }))
                                .child(detail),
                        )
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/staff_trace_list_tests.rs"]
mod tests;
