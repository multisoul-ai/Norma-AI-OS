//! 中栏工作空间单会话对话流（嵌入顶栏脉冲条与透镜条，复用原版 Norma 头像、可折叠思考轨迹与用户气泡）。

use super::messages::staff_avatar_badge;
use super::workspace_state::{StaffRightPaneMode, StaffRightTab};
use super::*;
use gpui::{
    div, linear_color_stop, linear_gradient, list, prelude::*, px, rgba, Div, Stateful, Window,
};
use ui::component::{
    button::{Button, ButtonVariants},
    Disableable, Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

// 让 GPUI 在输入框独立刷新时复用消息区。消息、决策、筛选等仍由宿主通知失效。
pub(super) struct StaffMessages(gpui::WeakEntity<MultisoulApp>);

impl Render for StaffMessages {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().children(
            self.0
                .update(cx, |app, cx| {
                    #[cfg(test)]
                    {
                        app.staff.ws.message_render_count += 1;
                    }
                    list(
                        app.staff.ws.list_state.clone(),
                        cx.processor(|app, ix, window, cx| {
                            app.render_workspace_message_item(ix, window, cx)
                        }),
                    )
                    .size_full()
                })
                .ok(),
        )
    }
}

impl MultisoulApp {
    pub(super) fn render_workspace_staff_chat(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.sync_staff_images_slot();
        self.ensure_staff_inputs(window, cx);
        self.staff.ws.sync_list_count();
        let theme = self.staff_theme();
        let pending_decisions = self.staff.ws.pending_decision_count();
        let has_messages =
            !self.staff.ws.messages.is_empty() || self.staff.ws.streaming_reply.is_some();
        let summary_text = self
            .staff
            .ws
            .session_meta
            .as_ref()
            .map(|m| m.memory_summary.trim().to_owned())
            .filter(|s| !s.is_empty());
        let turns = self.staff.ws.session_meta.as_ref().map_or(0, |m| m.round);

        let mut col = div()
            .id("staff-workspace-chat")
            .debug_selector(|| "staff-workspace-chat".into())
            .flex_1()
            .min_w(px(320.))
            .h_full()
            .rounded(px(20.))
            .bg(rgba(theme.panel))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_staff_pulse_bar(window, cx))
            .children(self.render_staff_lens_banner(cx));

        if pending_decisions > 0 {
            col = col.child(
                div()
                    .id("staff-sticky-decisions")
                    .debug_selector(|| "staff-sticky-decisions".into())
                    .flex_none()
                    .px(px(16.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(rgba(with_alpha(theme.accent_warm, 90)))
                    .bg(rgba(with_alpha(theme.accent_warm, 24)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .size(px(8.))
                                    .rounded_full()
                                    .bg(rgba(theme.accent_warm)),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_medium()
                                    .text_color(rgba(theme.accent_warm))
                                    .child(tf(
                                        "staff.chat.sticky_decisions",
                                        &[("count", pending_decisions.to_string())],
                                    )),
                            ),
                    )
                    .child(
                        Button::new("staff-sticky-decisions-view")
                            .custom(self.staff_link_style(cx))
                            .xsmall()
                            .h(px(24.))
                            .px(px(10.))
                            .rounded_full()
                            .label(t("staff.chat.sticky_view"))
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.switch_staff_right_mode(StaffRightPaneMode::Staff, cx);
                                app.staff.ws.right_tab = StaffRightTab::Decisions;
                                app.staff.ws.decision_filter =
                                    workspace_state::DecisionFilter::Pending;
                                if f32::from(window.viewport_size().width) < 1180.0 {
                                    app.staff.ws.narrow_drawer_open = true;
                                } else {
                                    app.staff.ws.right_pane_open = true;
                                }
                                cx.notify();
                            })),
                    ),
            );
        }

        if self.staff.ws.has_more_messages || summary_text.is_some() {
            let loading = self.staff.ws.loading_more_messages;
            let mem_open = self.staff.ws.memory_card_open;
            let mut bar = div()
                .flex_none()
                .px(px(16.))
                .py(px(6.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .border_b_1()
                .border_color(rgba(self.staff_line()));
            let mut row = div().flex().items_center().gap(px(8.));
            if self.staff.ws.has_more_messages {
                row = row.child(
                    Button::new("staff-load-earlier")
                        .debug_selector(|| "staff-load-earlier".into())
                        .custom(self.staff_button_style(false, cx))
                        .xsmall()
                        .h(px(26.))
                        .px(px(12.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(self.staff_line()))
                        .disabled(loading)
                        .label(if loading {
                            t("staff.chat.loading_earlier")
                        } else {
                            t("staff.chat.load_earlier")
                        })
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.load_more_workspace_messages(cx);
                        })),
                );
            }
            if summary_text.is_some() {
                row = row.child(
                    Button::new("staff-memory-pill")
                        .custom(self.staff_button_style(mem_open, cx))
                        .xsmall()
                        .h(px(26.))
                        .px(px(12.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(self.staff_line()))
                        .label(tf(
                            "staff.chat.memory_pill",
                            &[("turns", turns.to_string())],
                        ))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.staff.ws.memory_card_open = !app.staff.ws.memory_card_open;
                            cx.notify();
                        })),
                );
            }
            bar = bar.child(row);
            if mem_open {
                if let Some(summary) = summary_text {
                    bar = bar.child(
                        div()
                            .w_full()
                            .max_w(px(760.))
                            .min_w_0()
                            .px(px(14.))
                            .py(px(10.))
                            .rounded(px(12.))
                            .bg(rgba(self.staff_panel_subtle()))
                            .border_1()
                            .border_color(rgba(self.staff_line()))
                            .text_size(px(12.))
                            .text_color(rgba(theme.text_secondary))
                            .child(summary),
                    );
                }
            }
            col = col.child(bar);
        }

        if has_messages {
            let messages = self
                .staff
                .ws
                .message_view
                .get_or_insert_with(|| {
                    let host = cx.entity();
                    cx.new(|cx| {
                        cx.observe(&host, |_, _, cx| cx.notify()).detach();
                        StaffMessages(host.downgrade())
                    })
                })
                .clone();
            let top_fade_start = theme.panel;
            let top_fade_end = with_alpha(theme.panel, 0);
            col = col.child(
                div()
                    .id("staff-ws-messages")
                    .debug_selector(|| "staff-ws-messages".into())
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .px(px(20.))
                    .child(messages.cached(gpui::StyleRefinement::default().size_full()))
                    .child(div().absolute().top_0().left_0().right_0().h(px(20.)).bg(
                        linear_gradient(
                            180.,
                            linear_color_stop(rgba(top_fade_start), 0.),
                            linear_color_stop(rgba(top_fade_end), 1.),
                        ),
                    )),
            );
        } else {
            col = col.child(self.render_workspace_chat_empty(cx));
        }

        if let Some(error) = &self.staff.error {
            let destructive = theme.destructive;
            col = col.child(
                div().flex_none().px(px(20.)).pb(px(8.)).child(
                    div()
                        .max_w(px(760.))
                        .mx_auto()
                        .px(px(14.))
                        .py(px(8.))
                        .rounded(px(12.))
                        .bg(rgba(with_alpha(destructive, 24)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(12.5))
                                .text_color(rgba(destructive))
                                .child(error.clone()),
                        )
                        .child(
                            Button::new("staff-ws-error-dismiss")
                                .custom(self.staff_link_style(cx))
                                .xsmall()
                                .label(t("staff.right.present_toast_dismiss"))
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.staff.error = None;
                                    cx.notify();
                                })),
                        ),
                ),
            );
        }

        col.children(self.render_map_worker_chat_cards(cx))
            .children(self.render_hitl_checkpoint_banner(cx))
            .child(self.render_workspace_composer(window, cx))
    }

    fn render_workspace_chat_empty(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.staff_theme();
        let starters = [
            ("staff-starter-1", "staff.chat.starter_1"),
            ("staff-starter-2", "staff.chat.starter_2"),
            ("staff-starter-3", "staff.chat.starter_3"),
            ("staff-starter-4", "staff.chat.starter_4"),
        ];
        let mut chips = div()
            .mt(px(8.))
            .max_w(px(540.))
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(8.));
        for (id, key) in starters {
            let prompt = t(key).to_owned();
            chips = chips.child(
                Button::new(id)
                    .custom(self.staff_neutral_style(cx))
                    .small()
                    .h(px(34.))
                    .px(px(14.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(self.staff_line()))
                    .label(prompt.clone())
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let area = app.staff.ws.project_pulse_filter.clone();
                        app.send_workspace_staff_message(prompt.clone(), None, area, cx);
                    })),
            );
        }

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap(px(12.))
            .p(px(28.))
            .child(staff_avatar_badge(self, 56.0))
            .child(
                div()
                    .text_size(px(20.))
                    .font_semibold()
                    .child(t("staff.chat.empty_title")),
            )
            .child(
                div()
                    .max_w(px(460.))
                    .text_size(px(13.5))
                    .text_center()
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.chat.empty_hint")),
            )
            .child(chips)
    }
}
