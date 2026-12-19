//! 中栏工作空间单会话对话流（`gpui::list` 虚拟化分页、吸顶待我决定条、知识地图更新胶囊与排队输入）。

use super::workspace_state::{StaffRightPaneMode, StaffRightTab};
use super::*;
use brain::session_store::segments::SessionMessageRecord;
use gpui::{div, list, prelude::*, px, rgba, AnyElement, Div, Stateful, Window};
use norma::protocol::{ReplyStatus, StaffPart, StaffReply, TaskMessage};
use ui::component::{
    button::{Button, ButtonVariants},
    spinner::Spinner,
    Disableable, Icon, IconName, Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_workspace_staff_chat(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.ensure_staff_inputs(window, cx);
        self.staff.ws.sync_list_count();
        let theme = self.staff_theme();
        let pending_decisions = self.staff.ws.pending_decision_count();
        let has_messages =
            !self.staff.ws.messages.is_empty() || self.staff.ws.streaming_reply.is_some();

        let mut col = div()
            .id("staff-workspace-chat")
            .debug_selector(|| "staff-workspace-chat".into())
            .flex_1()
            .min_w(px(320.))
            .h_full()
            .rounded(px(16.))
            .bg(rgba(theme.panel))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .flex_col()
            .overflow_hidden();

        if pending_decisions > 0 {
            col = col.child(
                div()
                    .id("staff-sticky-decisions")
                    .debug_selector(|| "staff-sticky-decisions".into())
                    .flex_none()
                    .rounded_t(px(15.))
                    .px(px(14.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(rgba(with_alpha(theme.accent_warm, 90)))
                    .bg(rgba(with_alpha(theme.accent_warm, 26)))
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
                            .px(px(8.))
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

        if self.staff.ws.has_more_messages {
            let loading = self.staff.ws.loading_more_messages;
            col = col.child(
                div()
                    .flex_none()
                    .py(px(6.))
                    .flex()
                    .justify_center()
                    .border_b_1()
                    .border_color(rgba(self.staff_line()))
                    .child(
                        Button::new("staff-load-earlier")
                            .debug_selector(|| "staff-load-earlier".into())
                            .custom(self.staff_link_style(cx))
                            .xsmall()
                            .h(px(24.))
                            .px(px(12.))
                            .rounded_full()
                            .disabled(loading)
                            .label(if loading {
                                t("staff.chat.loading_earlier")
                            } else {
                                t("staff.chat.load_earlier")
                            })
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.load_more_workspace_messages(cx);
                            })),
                    ),
            );
        }

        if has_messages {
            let state = self.staff.ws.list_state.clone();
            col = col.child(
                div()
                    .id("staff-ws-messages")
                    .debug_selector(|| "staff-ws-messages".into())
                    .flex_1()
                    .min_h_0()
                    .px(px(16.))
                    .child(
                        list(
                            state,
                            cx.processor(|app, ix, window, cx| {
                                app.render_workspace_message_item(ix, window, cx)
                            }),
                        )
                        .size_full(),
                    ),
            );
        } else {
            col = col.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .gap(px(12.))
                    .p(px(28.))
                    .child(crate::app::chrome::brand_logo())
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
                    ),
            );
        }

        if let Some(error) = &self.staff.error {
            let destructive = theme.destructive;
            col = col.child(
                div().flex_none().px(px(18.)).pb(px(8.)).child(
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

        col.child(self.render_workspace_composer(window, cx))
    }

    fn render_workspace_message_item(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(record) = self.staff.ws.messages.get(index) {
            return self.render_session_record(record, index, window, cx);
        }
        if let Some(reply) = self.staff.ws.streaming_reply.as_ref() {
            return self.render_workspace_staff_reply(reply, index, false, window, cx);
        }
        div().into_any_element()
    }

    fn render_session_record(
        &self,
        record: &SessionMessageRecord,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.staff_theme();
        let highlighted = self.staff.ws.is_message_highlighted(record.seq);
        match &record.message {
            TaskMessage::User { text } => {
                let visible = norma::protocol::parse_image_message(text)
                    .map(|(body, _)| body)
                    .unwrap_or_else(|| text.clone());
                div()
                    .w_full()
                    .py(px(8.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .w(px(760.))
                            .flex_shrink_1()
                            .min_w_0()
                            .flex()
                            .justify_end()
                            .child(
                                div()
                                    .max_w(px(580.))
                                    .px(px(14.))
                                    .py(px(10.))
                                    .rounded(px(16.))
                                    .bg(rgba(theme.panel_high))
                                    .border_1()
                                    .border_color(rgba(if highlighted {
                                        theme.accent_cyan
                                    } else {
                                        self.staff_line()
                                    }))
                                    .text_size(px(14.))
                                    .child(visible),
                            ),
                    )
                    .into_any_element()
            }
            TaskMessage::Staff(reply) => {
                self.render_workspace_staff_reply(reply, index, highlighted, window, cx)
            }
            TaskMessage::WorkerFinished { outcome, text, .. } => div()
                .w_full()
                .py(px(6.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .w(px(760.))
                        .flex_shrink_1()
                        .min_w_0()
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(10.))
                        .bg(rgba(with_alpha(theme.text_primary, 10)))
                        .border_1()
                        .border_color(rgba(self.staff_line()))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_medium()
                                .text_color(rgba(theme.text_secondary))
                                .child(super::view::outcome_label(*outcome)),
                        )
                        .when(!text.is_empty(), |card| {
                            card.child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(rgba(theme.text_primary))
                                    .child(text.clone()),
                            )
                        }),
                )
                .into_any_element(),
            _ => div().into_any_element(),
        }
    }

    fn render_workspace_staff_reply(
        &self,
        reply: &StaffReply,
        index: usize,
        highlighted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.staff_theme();
        let running = reply.is_running();
        crate::app::staff::register_link_target(window, cx);

        let mut stack = div()
            .w(px(760.))
            .flex_shrink_1()
            .min_w_0()
            .p(px(10.))
            .rounded(px(12.))
            .border_1()
            .border_color(rgba(if highlighted {
                theme.accent_cyan
            } else {
                0x00000000
            }))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .font_semibold()
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.chat.staff_role")),
            );

        if running && reply.parts.is_empty() {
            stack = stack.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .text_color(rgba(theme.text_secondary))
                    .child(if self.motion.reduce_motion {
                        Icon::new(IconName::Loader)
                            .with_size(px(14.))
                            .into_any_element()
                    } else {
                        Spinner::new()
                            .with_size(px(14.))
                            .color(rgba(theme.accent_cyan).into())
                            .into_any_element()
                    })
                    .child(t("staff.response_waiting")),
            );
        }

        for (pos, part) in reply.parts.iter().enumerate() {
            match part {
                StaffPart::Text(text) => {
                    let md = if running {
                        text.clone()
                    } else {
                        crate::preview::rich_link::linkify_inline_paths(text)
                    };
                    stack = stack.child(
                        ui::component::text::TextView::markdown(
                            gpui::SharedString::from(format!("ws-staff-md-{index}-{pos}")),
                            md,
                        )
                        .on_link_click(crate::app::staff::handle_link_click)
                        .selectable(true)
                        .h_auto(),
                    );
                }
                StaffPart::MapUpdate(summary) => {
                    let wish_id = summary.wish_id.clone();
                    let map_id = summary.map_id.clone();
                    let changed = summary.node_ids.clone();
                    let cap_id = format!("staff-map-update-capsule-{index}-{pos}");
                    let cap_sel = cap_id.clone();
                    let cap_key = match summary.api_cmd.as_str() {
                        "create" => "staff.chat.map_capsule_create",
                        "expand-fog" => "staff.chat.map_capsule_expand_fog",
                        "set-node-status" => "staff.chat.map_capsule_status",
                        _ => "staff.chat.map_capsule_patch",
                    };
                    let capsule_text = tf(cap_key, &[("rev", summary.rev.to_string())]);
                    stack =
                        stack.child(
                            div()
                                .id(gpui::SharedString::from(cap_id))
                                .debug_selector(move || cap_sel.clone())
                                .px(px(10.))
                                .py(px(7.))
                                .rounded(px(10.))
                                .bg(rgba(with_alpha(theme.accent_cyan, 22)))
                                .border_1()
                                .border_color(rgba(with_alpha(theme.accent_cyan, 90)))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(12.))
                                        .text_color(rgba(theme.accent_cyan))
                                        .child(capsule_text),
                                )
                                .child(
                                    Button::new(gpui::SharedString::from(format!(
                                        "staff-map-capsule-btn-{index}-{pos}"
                                    )))
                                    .custom(self.staff_link_style(cx))
                                    .xsmall()
                                    .h(px(24.))
                                    .px(px(8.))
                                    .rounded_full()
                                    .label(t("staff.chat.view_on_map"))
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.staff.ws.focused_wish_id = Some(wish_id.clone());
                                        app.staff.ws.focused_map_id = Some(map_id.clone());
                                        if let Some(first) = changed.first() {
                                            app.staff.ws.selected_node_id = Some(first.clone());
                                        }
                                        app.staff.ws.mark_nodes_highlighted(&map_id, &changed);
                                        app.switch_staff_right_mode(StaffRightPaneMode::Staff, cx);
                                        app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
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
                _ => {}
            }
        }

        let note = match reply.status {
            ReplyStatus::Stopped => Some("staff.reply_stopped"),
            ReplyStatus::Failed => Some("staff.response_failed"),
            ReplyStatus::Running | ReplyStatus::Done => None,
        };
        if let Some(key) = note {
            stack = stack.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgba(theme.accent_warm))
                    .child(t(key)),
            );
        }

        div()
            .w_full()
            .py(px(8.))
            .flex()
            .justify_center()
            .child(stack)
            .into_any_element()
    }
}
