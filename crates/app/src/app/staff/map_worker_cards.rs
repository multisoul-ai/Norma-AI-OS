//! 幕僚聊天流中的多推进图 ACP Worker 审批卡与原生提问卡（带来源推进图徽章，原路回传真实 JSON-RPC 结果）。

use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Focusable, Window};
use norma::protocol::QuestionAnswer;
use ui::component::{
    button::{Button, ButtonVariants},
    input::Input,
    Disableable, Sizable, StyledExt,
};
use ui::i18n::text as t;
use ui::icons::with_alpha;

impl MultisoulApp {
    /// 渲染来自各并行推进图 ACP Worker 的待审批目录外/高危权限卡与待回答提问卡。
    pub(super) fn render_map_worker_chat_cards(&self, cx: &mut Context<Self>) -> Option<Div> {
        let requests = self.staff.ws.visible_worker_requests()?;
        if requests.permissions.is_empty() && requests.questions.is_empty() {
            return None;
        }
        let theme = self.staff_theme();
        let mut stack = div()
            .flex_none()
            .px(px(20.))
            .pb(px(6.))
            .flex()
            .flex_col()
            .gap(px(6.));

        for perm in &requests.permissions {
            let reason_label = match perm.reason.as_str() {
                "staff.map_worker.path_review" => t("staff.map_worker.path_review"),
                "staff.map_worker.command_review" => t("staff.map_worker.command_review"),
                _ => t("staff.map_worker.scope_review"),
            };
            let allow_id = perm.request_id.clone();
            let deny_id = perm.request_id.clone();
            let allow_btn = format!("staff-mw-perm-allow-{}", perm.request_id);
            let deny_btn = format!("staff-mw-perm-deny-{}", perm.request_id);
            stack = stack.child(
                div()
                    .id(gpui::SharedString::from(format!(
                        "staff-mw-perm-card-{}",
                        perm.request_id
                    )))
                    .max_w(px(760.))
                    .w_full()
                    .mx_auto()
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(14.))
                    .bg(rgba(theme.panel_high))
                    .border_1()
                    .border_color(rgba(with_alpha(theme.accent_warm, 130)))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(6.))
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(rgba(with_alpha(theme.accent_warm, 34)))
                                    .text_size(px(10.5))
                                    .font_semibold()
                                    .text_color(rgba(theme.accent_warm))
                                    .child(t("staff.map_worker.perm_badge")),
                            )
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(1.5))
                                    .rounded(px(6.))
                                    .bg(rgba(self.staff_field()))
                                    .text_size(px(10.5))
                                    .text_color(rgba(theme.text_secondary))
                                    .child(
                                        self.staff
                                            .ws
                                            .maps
                                            .get(&perm.map_id)
                                            .map(|map| map.destination_summary.clone())
                                            .unwrap_or_else(|| perm.map_id.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_semibold()
                                    .text_color(rgba(theme.text_primary))
                                    .child(perm.tool.clone()),
                            ),
                    )
                    .when(!perm.summary.trim().is_empty(), |card| {
                        card.child(
                            div()
                                .px(px(9.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .bg(rgba(theme.panel))
                                .text_size(px(11.5))
                                .text_color(rgba(theme.text_secondary))
                                .child(perm.summary.clone()),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgba(theme.accent_warm))
                            .child(reason_label),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                Button::new(gpui::SharedString::from(allow_btn))
                                    .custom(self.staff_primary_style(cx))
                                    .xsmall()
                                    .h(px(28.))
                                    .px(px(12.))
                                    .rounded_full()
                                    .label(t("staff.map_worker.perm_allow"))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.resolve_map_worker_permission(&allow_id, true, cx);
                                    })),
                            )
                            .child(
                                Button::new(gpui::SharedString::from(deny_btn))
                                    .custom(self.staff_danger_style(cx))
                                    .xsmall()
                                    .h(px(28.))
                                    .px(px(12.))
                                    .rounded_full()
                                    .label(t("staff.map_worker.perm_deny"))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.resolve_map_worker_permission(&deny_id, false, cx);
                                    })),
                            ),
                    ),
            );
        }

        for q in &requests.questions {
            let qid_submit = q.question_id.clone();
            let qid_skip = q.question_id.clone();
            let mut card = div()
                .id(gpui::SharedString::from(format!(
                    "staff-mw-q-card-{}",
                    q.question_id
                )))
                .max_w(px(760.))
                .w_full()
                .mx_auto()
                .px(px(14.))
                .py(px(10.))
                .rounded(px(14.))
                .bg(rgba(theme.panel_high))
                .border_1()
                .border_color(rgba(with_alpha(theme.accent, 130)))
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(
                            div()
                                .px(px(7.))
                                .py(px(1.5))
                                .rounded_full()
                                .bg(rgba(with_alpha(theme.accent, 34)))
                                .text_size(px(10.5))
                                .font_semibold()
                                .text_color(rgba(theme.accent))
                                .child(t("staff.map_worker.question_badge")),
                        )
                        .child(
                            div()
                                .px(px(7.))
                                .py(px(1.5))
                                .rounded(px(6.))
                                .bg(rgba(self.staff_field()))
                                .text_size(px(10.5))
                                .text_color(rgba(theme.text_secondary))
                                .child(
                                    self.staff
                                        .ws
                                        .maps
                                        .get(&q.map_id)
                                        .map(|map| map.destination_summary.clone())
                                        .unwrap_or_else(|| q.map_id.clone()),
                                ),
                        ),
                );
            for item in &q.items {
                let mut opts = div().flex().items_center().flex_wrap().gap(px(5.));
                let picked = q.selected.get(&item.key).cloned().unwrap_or_default();
                for opt in &item.options {
                    let is_on = picked.iter().any(|k| k == &opt.key);
                    let qid = q.question_id.clone();
                    let item_key = item.key.clone();
                    let opt_key = opt.key.clone();
                    let multi = item.multiple;
                    opts = opts.child(
                        Button::new(gpui::SharedString::from(format!(
                            "mw-q-{}-{}-{}",
                            q.question_id, item.key, opt.key
                        )))
                        .custom(self.staff_button_style(is_on, cx))
                        .xsmall()
                        .h(px(24.))
                        .px(px(9.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(if is_on {
                            self.staff_selected_line()
                        } else {
                            self.staff_line()
                        }))
                        .label(opt.label.clone())
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(entry) =
                                app.staff.ws.visible_worker_requests_mut().and_then(|r| {
                                    r.questions.iter_mut().find(|e| e.question_id == qid)
                                })
                            {
                                let vec = entry.selected.entry(item_key.clone()).or_default();
                                if multi {
                                    if let Some(pos) = vec.iter().position(|k| k == &opt_key) {
                                        vec.remove(pos);
                                    } else {
                                        vec.push(opt_key.clone());
                                    }
                                } else {
                                    vec.clear();
                                    vec.push(opt_key.clone());
                                }
                                cx.notify();
                            }
                        })),
                    );
                }
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_medium()
                                .text_color(rgba(theme.text_primary))
                                .child(item.prompt.clone()),
                        )
                        .child(opts),
                );
            }
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Button::new(gpui::SharedString::from(format!(
                            "mw-q-submit-{}",
                            q.question_id
                        )))
                        .custom(self.staff_primary_style(cx))
                        .xsmall()
                        .h(px(28.))
                        .px(px(12.))
                        .rounded_full()
                        .label(t("staff.map_worker.question_submit"))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let answers = app
                                .staff
                                .ws
                                .visible_worker_requests()
                                .and_then(|r| {
                                    r.questions.iter().find(|e| e.question_id == qid_submit)
                                })
                                .map(|e| {
                                    e.items
                                        .iter()
                                        .map(|it| QuestionAnswer {
                                            key: it.key.clone(),
                                            selected: e
                                                .selected
                                                .get(&it.key)
                                                .cloned()
                                                .unwrap_or_default(),
                                            text: None,
                                        })
                                        .collect::<Vec<_>>()
                                });
                            app.resolve_map_worker_question(&qid_submit, answers, cx);
                        })),
                    )
                    .child(
                        Button::new(gpui::SharedString::from(format!(
                            "mw-q-skip-{}",
                            q.question_id
                        )))
                        .custom(self.staff_neutral_style(cx))
                        .xsmall()
                        .h(px(28.))
                        .px(px(10.))
                        .rounded_full()
                        .label(t("staff.map_worker.question_skip"))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.resolve_map_worker_question(&qid_skip, None, cx);
                        })),
                    ),
            );
            stack = stack.child(card);
        }

        Some(stack)
    }

    pub(super) fn render_map_worker_trace_drawer(
        &mut self,
        map_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.staff_theme();
        let traces = self
            .staff
            .ws
            .map_worker_traces
            .get(map_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut list = div()
            .id("staff-map-worker-trace-list")
            .max_h(px(96.))
            .overflow_hidden()
            .p(px(6.))
            .rounded(px(9.))
            .bg(rgba(theme.panel))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .flex_col()
            .gap(px(4.));
        if traces.is_empty() {
            list = list.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.text_tertiary))
                    .child(t("staff.map_worker.trace_empty")),
            );
        } else {
            list = list.h(px(96.)).child(self.trace_view(map_id, cx));
        }

        let mut drawer = div().flex().flex_col().gap(px(5.)).child(list);
        if self
            .staff
            .ws
            .maps
            .get(map_id)
            .and_then(|m| m.host_schedule.as_ref())
            .is_some_and(|s| {
                !matches!(
                    s.control,
                    norma::protocol::HostControl::Enabled | norma::protocol::HostControl::Paused
                )
            })
        {
            return drawer;
        }
        if let Some(input) = self.staff.ws.map_worker_input.clone() {
            let can_send = !input.read(cx).value().trim().is_empty();
            let q_input = input.clone();
            let i_input = input.clone();
            drawer = drawer.child(
                div()
                    .h(px(30.))
                    .pl(px(9.))
                    .pr(px(4.))
                    .rounded(px(8.))
                    .bg(rgba(theme.panel))
                    .border_1()
                    .border_color(rgba(if input.focus_handle(cx).is_focused(window) {
                        theme.accent
                    } else {
                        self.staff_line()
                    }))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&input)
                                .appearance(false)
                                .text_size(px(11.5))
                                .cleanable(true),
                        ),
                    )
                    .child(
                        Button::new("staff-map-worker-queue-send")
                            .debug_selector(|| "staff-map-worker-queue-send".into())
                            .custom(self.staff_neutral_style(cx))
                            .xsmall()
                            .h(px(22.))
                            .px(px(7.))
                            .rounded(px(6.))
                            .disabled(!can_send)
                            .label(t("staff.map_worker.btn_queue_send"))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.submit_map_worker_input(&q_input, false, window, cx);
                            })),
                    )
                    .child(
                        Button::new("staff-map-worker-interrupt-send")
                            .debug_selector(|| "staff-map-worker-interrupt-send".into())
                            .custom(self.staff_primary_style(cx))
                            .xsmall()
                            .h(px(22.))
                            .px(px(7.))
                            .rounded(px(6.))
                            .disabled(!can_send)
                            .label(t("staff.map_worker.btn_interrupt_send"))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.submit_map_worker_input(&i_input, true, window, cx);
                            })),
                    ),
            );
        }
        drawer
    }
}
