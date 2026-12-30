//! 中栏工作空间单会话对话流（嵌入顶栏脉冲条与透镜条，复用原版 Norma 头像、可折叠思考轨迹与用户气泡）。

use super::messages::staff_avatar_badge;
use super::workspace_state::{StaffRightPaneMode, StaffRightTab};
use super::*;
use gpui::{div, list, prelude::*, px, rgba, Div, Focusable, Stateful, Window};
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
                        app.staff
                            .matters
                            .list
                            .clone()
                            .unwrap_or_else(|| app.staff.ws.list_state.clone()),
                        cx.processor(|app, ix, window, cx| {
                            let Some(&index) = app.staff.matters.visible.get(ix) else {
                                return div().into_any_element();
                            };
                            if index == super::matters::DELIVERY_ROW {
                                return div().children(app.delivery_row(cx)).into_any_element();
                            }
                            app.render_workspace_message_item(index, window, cx)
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
        chat_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.ensure_staff_inputs(window, cx);
        let switched = self.staff.matters.parent != self.current_staff_image_key();
        self.sync_matter(window, cx);
        self.sync_staff_images_slot();
        self.restore_inputs(window, cx);
        if switched && self.staff.ws.drafts.restored {
            self.persist_inputs(cx);
        }
        self.staff.ws.sync_list_count();
        let theme = self.staff_theme();
        let pending_decisions = self.staff.ws.pending_decision_count();
        let has_messages = !self.staff.matters.visible.is_empty();
        let summary_text = self
            .staff
            .ws
            .session_meta
            .as_ref()
            .map(|m| m.memory_summary.trim().to_owned())
            .filter(|s| !s.is_empty() && self.staff.ws.chat_wish().is_none());
        let turns = self.staff.ws.session_meta.as_ref().map_or(0, |m| m.round);

        let limit =
            if self.staff.ws.right_pane_open && f32::from(window.viewport_size().width) >= 1180. {
                692.
            } else {
                748.
            };
        let inset = ((chat_width - limit) / 2.).max(16.);
        let mut col = div()
            .id("staff-workspace-chat")
            .debug_selector(|| "staff-workspace-chat".into())
            .flex_1()
            .min_w(px(320.))
            .h_full()
            .bg(rgba(theme.panel))
            .px(px(inset))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_staff_pulse_bar(window, cx))
            .children(self.matter_heading(cx))
            .children(self.review_notice(cx))
            .when(self.staff.ws.chat_wish().is_none(), |el| {
                el.children(self.render_staff_lens_banner(cx))
            });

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
            col = col.child(
                div()
                    .id("staff-ws-messages")
                    .debug_selector(|| "staff-ws-messages".into())
                    .flex_1()
                    .min_h_0()
                    .child(messages.cached(gpui::StyleRefinement::default().size_full())),
            );
        } else {
            col = col.child(self.render_workspace_chat_empty(window, cx));
        }

        let recipient = self.staff.ws.chat_wish().map(|w| w.id.clone());
        if let Some(error) = self
            .staff
            .ws
            .turn_errors
            .get(&recipient)
            .or(self.staff.error.as_ref())
        {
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
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if app.staff.ws.turn_errors.remove(&recipient).is_none() {
                                        app.staff.error = None;
                                    }
                                    cx.notify();
                                })),
                        ),
                ),
            );
        }

        col.children(self.render_map_worker_chat_cards(cx))
            .children(self.render_hitl_checkpoint_banner(cx))
            .child(self.render_workspace_composer(chat_width - 2. * inset, window, cx))
    }

    fn render_workspace_chat_empty(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let space = div().id("staff-welcome-scroll").flex_1().min_h_0();
        if let Some(w) = self.staff.ws.chat_wish() {
            let theme = self.staff_theme();
            if self
                .staff
                .ws
                .focused_map()
                .is_some_and(|m| !m.delivery.versions.is_empty())
            {
                return space;
            }
            return space
                .px(px(0.))
                .pt(px(22.))
                .text_size(px(14.))
                .text_color(rgba(theme.text_secondary))
                .whitespace_normal()
                .child(
                    w.note
                        .clone()
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or_else(|| {
                            t(if w.status == norma::protocol::WishStatus::Done {
                                "staff.matter.done_hint"
                            } else {
                                "staff.matter.discuss"
                            })
                            .to_owned()
                        }),
                );
        }
        let compact = !self.staff.images.is_empty();
        // 矮窗带图长稿与筛选条之间可能放不下一行标题，留白给草稿。
        if compact && window.viewport_size().height < px(660.) {
            return space;
        }
        let theme = self.staff_theme();
        let starters = [
            ("staff-starter-1", "staff.chat.starter_1"),
            ("staff-starter-2", "staff.chat.starter_2"),
            ("staff-starter-3", "staff.chat.starter_3"),
            ("staff-starter-4", "staff.chat.starter_4"),
        ];
        let mut chips = div()
            .mt(px(8.))
            .w_full()
            .max_w(px(540.))
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(8.));
        for (id, key) in starters {
            let prompt = t(key).to_owned();
            chips = chips.child(
                Button::new(id)
                    .debug_selector(move || id.into())
                    .max_w_full()
                    .custom(self.staff_neutral_style(cx))
                    .small()
                    .h(px(34.))
                    .px(px(14.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(self.staff_line()))
                    .map(self.composer_hint(prompt.clone()))
                    .child(div().min_w_0().truncate().child(prompt.clone()))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if let Some(input) = app.staff.input.clone() {
                            let draft = input.read(cx).value().to_string();
                            let value = if draft.is_empty() {
                                prompt.clone()
                            } else {
                                format!("{draft}\n{prompt}")
                            };
                            input.update(cx, |state, cx| state.set_value(value, window, cx));
                            input.focus_handle(cx).focus(window, cx);
                        }
                    })),
            );
        }

        let welcome = div()
            .debug_selector(|| "staff-welcome".into())
            .flex_none()
            .my_auto()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .when(!compact, |col| col.child(staff_avatar_badge(self, 56.0)))
            .child(
                div()
                    .text_size(px(20.))
                    .text_center()
                    .font_semibold()
                    .child(t("staff.chat.empty_title")),
            )
            .when(!compact, |col| {
                col.child(
                    div()
                        .max_w(px(460.))
                        .text_size(px(13.5))
                        .text_center()
                        .text_color(rgba(theme.text_secondary))
                        .child(t("staff.chat.empty_hint")),
                )
            })
            .child(chips);
        space
            .mt(px(12.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .child(welcome)
    }
}
