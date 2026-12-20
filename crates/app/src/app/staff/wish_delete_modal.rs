//! 愿望软删除确认弹窗（展示完整标题、保留影响、运行中二次保护、可取消）、失败提示条与可恢复提示条触发器。

use super::*;
use gpui::{div, prelude::*, px, rgba, Div, MouseButton, Stateful};
use norma::protocol::{WishOwner, WishStatus};
use ui::component::{
    button::{Button, ButtonVariants},
    Disableable, IconName, Sizable, StyledExt,
};
use ui::i18n::text as t;
use ui::icons::with_alpha;

impl MultisoulApp {
    /// 左侧愿望清单内的可关闭失败/保护提示条（宽窄窗与浅深色均直接可见）。
    pub(super) fn render_wish_error_banner(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let error = self.staff.ws.wish_error.as_ref()?.clone();
        let theme = self.staff_theme();
        let destructive = theme.destructive;
        Some(
            div()
                .id("staff-wish-error")
                .debug_selector(|| "staff-wish-error".into())
                .flex_none()
                .mx(px(4.))
                .mb(px(4.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(10.))
                .bg(rgba(with_alpha(destructive, 24)))
                .border_1()
                .border_color(rgba(with_alpha(destructive, 96)))
                .flex()
                .items_start()
                .gap(px(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_size(px(11.5))
                        .line_height(gpui::relative(1.4))
                        .text_color(rgba(destructive))
                        .child(error),
                )
                .child(
                    Button::new("staff-wish-error-dismiss")
                        .debug_selector(|| "staff-wish-error-dismiss".into())
                        .custom(self.staff_button_style(false, cx))
                        .xsmall()
                        .flex_none()
                        .w(px(20.))
                        .h(px(20.))
                        .p(px(0.))
                        .rounded(px(5.))
                        .icon(IconName::Close)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.staff.ws.wish_error = None;
                            cx.notify();
                        })),
                ),
        )
    }

    /// 愿望软删除确认弹窗：完整展示标题、归属与影响说明（保留推进图与记录、可恢复），支持取消与运行中二次拦截。
    pub(super) fn render_wish_delete_modal(
        &self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let confirm = self.staff.ws.wish_delete_confirm.clone()?;
        let theme = self.staff_theme();
        let running_now = self.staff.ws.wish_running_protection(&confirm.id).is_some();
        let (owner_bg, owner_fg) = match confirm.owner {
            WishOwner::Me => (with_alpha(theme.accent_warm, 30), theme.accent_warm),
            WishOwner::Agent => (with_alpha(theme.accent, 28), theme.accent),
        };
        let impact_key = if confirm.map_id.is_some() {
            "staff.wishes.delete_impact_with_map"
        } else {
            "staff.wishes.delete_impact_basic"
        };
        let wish_id_confirm = confirm.id.clone();
        let (cancel, delete) = window
            .use_keyed_state("wish-delete-focus", cx, |_, cx| {
                (cx.focus_handle(), cx.focus_handle())
            })
            .read(cx)
            .clone();
        if running_now || !delete.is_focused(window) {
            cancel.focus(window, cx);
        }
        let buttons = (cancel.clone(), delete.clone());

        Some(
            div()
                .id("staff-wish-delete-modal")
                .capture_key_down(move |event, window, cx| {
                    if event.keystroke.key == "tab" {
                        let next = if !running_now && buttons.0.is_focused(window) {
                            &buttons.1
                        } else {
                            &buttons.0
                        };
                        next.focus(window, cx);
                        cx.stop_propagation();
                        window.prevent_default();
                    }
                })
                .debug_selector(|| "staff-wish-delete-modal".into())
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
                        app.focus_handle.focus(window, cx);
                        app.user_cancel_delete_wish(cx);
                    }),
                )
                .child(
                    div()
                        .id("staff-wish-delete-dialog")
                        .debug_selector(|| "staff-wish-delete-dialog".into())
                        .w_full()
                        .max_w(px(420.))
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
                                .child(t("staff.wishes.delete_confirm_title")),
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
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .px(px(6.))
                                                .py(px(1.5))
                                                .rounded(px(4.))
                                                .bg(rgba(owner_bg))
                                                .text_size(px(10.))
                                                .font_semibold()
                                                .text_color(rgba(owner_fg))
                                                .child(if confirm.owner == WishOwner::Me {
                                                    t("staff.wishes.owner_me")
                                                } else {
                                                    t("staff.wishes.owner_agent")
                                                }),
                                        )
                                        .when(confirm.status == WishStatus::Done, |r| {
                                            r.child(
                                                div()
                                                    .px(px(6.))
                                                    .py(px(1.5))
                                                    .rounded_full()
                                                    .bg(rgba(with_alpha(theme.success, 24)))
                                                    .text_size(px(10.))
                                                    .text_color(rgba(theme.success))
                                                    .child(t("staff.wishes.section_done")),
                                            )
                                        })
                                        .when(confirm.map_id.is_some(), |r| {
                                            r.child(
                                                div()
                                                    .px(px(6.))
                                                    .py(px(1.5))
                                                    .rounded_full()
                                                    .bg(rgba(self.staff_field()))
                                                    .text_size(px(10.))
                                                    .text_color(rgba(theme.text_secondary))
                                                    .child(t("staff.wishes.mapped")),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .id("wish-delete-title")
                                        .w_full()
                                        .min_w_0()
                                        .max_h(px(148.))
                                        .overflow_y_scroll()
                                        .whitespace_normal()
                                        .text_size(px(13.))
                                        .font_medium()
                                        .line_height(gpui::relative(1.4))
                                        .text_color(rgba(theme.text_primary))
                                        .child(confirm.title),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(px(12.5))
                                .line_height(gpui::relative(1.5))
                                .text_color(rgba(theme.text_secondary))
                                .child(t(impact_key)),
                        )
                        .when(running_now, |card| {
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
                                    .child(t("staff.wishes.delete_blocked_running")),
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
                                    Button::new("staff-wish-delete-cancel")
                                        .track_focus(&cancel)
                                        .debug_selector(|| "staff-wish-delete-cancel".into())
                                        .custom(self.staff_neutral_style(cx))
                                        .small()
                                        .h(px(32.))
                                        .px(px(14.))
                                        .rounded(px(8.))
                                        .label(t("staff.map.cancel"))
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.focus_handle.focus(window, cx);
                                            app.user_cancel_delete_wish(cx);
                                        })),
                                )
                                .child(
                                    Button::new("staff-wish-delete-confirm")
                                        .track_focus(&delete)
                                        .debug_selector(|| "staff-wish-delete-confirm".into())
                                        .custom(self.staff_danger_style(cx))
                                        .small()
                                        .h(px(32.))
                                        .px(px(14.))
                                        .rounded(px(8.))
                                        .disabled(running_now)
                                        .label(t("staff.wishes.delete_confirm_cta"))
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.focus_handle.focus(window, cx);
                                            app.user_confirm_delete_wish(
                                                wish_id_confirm.clone(),
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                ),
        )
    }
}
