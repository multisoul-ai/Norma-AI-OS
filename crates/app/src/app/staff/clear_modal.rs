//! 工作空间幕僚 `/clear` 清空当前对话确认弹窗（默认聚焦取消，支持键盘焦点循环与影响范围明示）。

use super::*;
use gpui::{div, prelude::*, px, rgba, Div, MouseButton, Stateful};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_clear_conversation_modal(
        &self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let confirm = self.staff.ws.slash.clear_conversation_confirm.clone()?;
        let theme = self.staff_theme();
        let (cancel, confirm_btn) = window
            .use_keyed_state("staff-clear-chat-focus", cx, |_, cx| {
                (cx.focus_handle(), cx.focus_handle())
            })
            .read(cx)
            .clone();
        if !confirm_btn.is_focused(window) {
            cancel.focus(window, cx);
        }
        let buttons = (cancel.clone(), confirm_btn.clone());

        Some(
            div()
                .id("staff-clear-chat-modal")
                .debug_selector(|| "staff-clear-chat-modal".into())
                .capture_key_down(move |event, window, cx| {
                    if event.keystroke.key == "tab" {
                        let next = if buttons.0.is_focused(window) {
                            &buttons.1
                        } else {
                            &buttons.0
                        };
                        next.focus(window, cx);
                        cx.stop_propagation();
                        window.prevent_default();
                    }
                })
                .absolute()
                .inset_0()
                .px(px(16.))
                .bg(rgba(0x00000080))
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, _, window, cx| {
                        app.user_cancel_clear_conversation(window, cx);
                    }),
                )
                .child(
                    div()
                        .id("staff-clear-chat-dialog")
                        .debug_selector(|| "staff-clear-chat-dialog".into())
                        .w_full()
                        .max_w(px(430.))
                        .p(px(20.))
                        .rounded(px(16.))
                        .bg(rgba(theme.panel))
                        .border_1()
                        .border_color(rgba(self.staff_line_strong()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_semibold()
                                .text_color(rgba(theme.text_primary))
                                .child(t("staff.clear.confirm_title")),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .px(px(12.))
                                .py(px(10.))
                                .rounded(px(10.))
                                .bg(rgba(self.staff_panel_subtle()))
                                .border_1()
                                .border_color(rgba(self.staff_line()))
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .whitespace_normal()
                                        .text_size(px(12.5))
                                        .line_height(gpui::relative(1.45))
                                        .text_color(rgba(theme.text_primary))
                                        .child(tf(
                                            "staff.clear.impact_wipe",
                                            &[("count", confirm.message_count.to_string())],
                                        )),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .whitespace_normal()
                                        .text_size(px(12.))
                                        .line_height(gpui::relative(1.45))
                                        .text_color(rgba(theme.text_secondary))
                                        .child(t("staff.clear.impact_keep")),
                                ),
                        )
                        .when(confirm.had_running_turn, |card| {
                            card.child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .px(px(10.))
                                    .py(px(8.))
                                    .rounded(px(8.))
                                    .bg(rgba(with_alpha(theme.accent_warm, 26)))
                                    .border_1()
                                    .border_color(rgba(with_alpha(theme.accent_warm, 110)))
                                    .whitespace_normal()
                                    .text_size(px(12.))
                                    .text_color(rgba(theme.accent_warm))
                                    .child(t("staff.clear.running_turn_notice")),
                            )
                        })
                        .child(
                            div()
                                .pt(px(4.))
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    Button::new("staff-clear-chat-cancel")
                                        .track_focus(&cancel)
                                        .debug_selector(|| "staff-clear-chat-cancel".into())
                                        .custom(self.staff_neutral_style(cx))
                                        .small()
                                        .h(px(32.))
                                        .px(px(14.))
                                        .rounded(px(8.))
                                        .label(t("staff.map.cancel"))
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.user_cancel_clear_conversation(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("staff-clear-chat-confirm")
                                        .track_focus(&confirm_btn)
                                        .debug_selector(|| "staff-clear-chat-confirm".into())
                                        .custom(self.staff_danger_style(cx))
                                        .small()
                                        .h(px(32.))
                                        .px(px(14.))
                                        .rounded(px(8.))
                                        .label(t("staff.clear.confirm_cta"))
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.user_confirm_clear_conversation(window, cx);
                                        })),
                                ),
                        ),
                ),
        )
    }
}
