//! 中栏工作空间单会话底部输入框（支持附带愿望芯片、思考中继续输入排队与停止生成退回草稿）。

use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Focusable, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    input::Textarea,
    Disableable, IconName, Sizable,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_workspace_composer(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let input = self.staff.input.as_ref().expect("staff input initialized");
        let theme = self.staff_theme();
        let queued = self.staff.ws.pending_wake.queued_count();
        let attached_wish = self
            .staff
            .ws
            .attached_wish_id
            .as_deref()
            .and_then(|id| self.staff.ws.wishes.iter().find(|w| w.id == id))
            .cloned();
        let can_send = !input.read(cx).value().trim().is_empty() || !self.staff.images.is_empty();

        div().flex_none().px(px(16.)).pt(px(8.)).pb(px(16.)).child(
            div()
                .max_w(px(760.))
                .mx_auto()
                .flex()
                .flex_col()
                .gap(px(6.))
                .when(queued > 0, |wrap| {
                    wrap.child(
                        div()
                            .id("staff-queued-banner")
                            .debug_selector(|| "staff-queued-banner".into())
                            .px(px(12.))
                            .py(px(5.))
                            .rounded(px(8.))
                            .bg(rgba(with_alpha(theme.accent_cyan, 20)))
                            .text_size(px(11.5))
                            .text_color(rgba(theme.accent_cyan))
                            .child(tf(
                                "staff.chat.queued_badge",
                                &[("count", queued.to_string())],
                            )),
                    )
                })
                .when_some(attached_wish, |wrap, wish| {
                    wrap.child(
                        div()
                            .px(px(10.))
                            .py(px(4.))
                            .rounded(px(8.))
                            .bg(rgba(with_alpha(theme.accent_violet, 26)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgba(theme.accent_violet))
                                    .child(tf(
                                        "staff.chat.attached_wish",
                                        &[("title", wish.title)],
                                    )),
                            )
                            .child(
                                Button::new("staff-clear-attached-wish")
                                    .custom(self.staff_link_style(cx))
                                    .xsmall()
                                    .label(t("staff.chat.clear_attached"))
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.staff.ws.attached_wish_id = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                })
                .child(
                    div()
                        .id("staff-ws-composer")
                        .debug_selector(|| "staff-ws-composer".into())
                        .border_1()
                        .border_color(rgba(if input.focus_handle(cx).is_focused(window) {
                            theme.accent_cyan
                        } else {
                            self.staff_line()
                        }))
                        .rounded(px(18.))
                        .bg(rgba(theme.panel_high))
                        .pl(px(14.))
                        .pr(px(8.))
                        .py(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .when(!self.staff.images.is_empty(), |c| {
                            c.child(self.staff_image_chips(cx))
                        })
                        .capture_action(cx.listener(
                            |app, action: &ui::component::input::Enter, window, cx| {
                                if !action.shift {
                                    app.submit_workspace_composer(window, cx);
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .capture_action(cx.listener(
                            |app, _: &ui::component::input::Paste, _, cx| {
                                if app.paste_staff_clipboard_image(cx) {
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .child(
                            div()
                                .w_full()
                                .min_h(px(34.))
                                .max_h(px(120.))
                                .child(Textarea::new(input).appearance(false).text_size(px(14.))),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    Button::new("staff-ws-attach-image")
                                        .debug_selector(|| "staff-ws-attach-image".into())
                                        .custom(self.staff_image_attach_style(cx))
                                        .with_size(px(30.))
                                        .rounded_full()
                                        .icon(IconName::Plus)
                                        .tooltip(t("staff.attach_image"))
                                        .disabled(self.staff.image_uploads > 0)
                                        .on_click(
                                            cx.listener(|app, _, _, cx| app.pick_staff_image(cx)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .when(self.staff.ws.generating, |row| {
                                            let input_focus = input.focus_handle(cx);
                                            row.child(
                                                Button::new("staff-ws-stop")
                                                    .debug_selector(|| "staff-ws-stop".into())
                                                    .custom(self.staff_neutral_style(cx))
                                                    .with_size(px(32.))
                                                    .rounded_full()
                                                    .child(
                                                        div()
                                                            .size(px(10.))
                                                            .rounded(px(2.))
                                                            .bg(rgba(theme.text_primary)),
                                                    )
                                                    .tooltip(t("staff.stop_generation"))
                                                    .on_click(cx.listener(
                                                        move |app, _, window, cx| {
                                                            app.stop_workspace_staff_turn(cx);
                                                            if let Some(draft) =
                                                                app.staff.drafts.remove("")
                                                            {
                                                                if let Some(inp) =
                                                                    app.staff.input.clone()
                                                                {
                                                                    inp.update(cx, |s, cx| {
                                                                        s.set_value(
                                                                            draft, window, cx,
                                                                        )
                                                                    });
                                                                }
                                                            }
                                                            input_focus.focus(window, cx);
                                                        },
                                                    )),
                                            )
                                        })
                                        .child(
                                            Button::new("staff-ws-send")
                                                .debug_selector(|| "staff-ws-send".into())
                                                .custom(self.staff_primary_style(cx))
                                                .with_size(px(32.))
                                                .rounded_full()
                                                .icon(IconName::ArrowUp)
                                                .tooltip(t("staff.send"))
                                                .disabled(!can_send)
                                                .on_click(cx.listener(|app, _, window, cx| {
                                                    app.submit_workspace_composer(window, cx);
                                                })),
                                        ),
                                ),
                        ),
                ),
        )
    }

    pub(super) fn submit_workspace_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.staff.input.clone() else {
            return;
        };
        let raw = input.read(cx).value().trim().to_owned();
        if raw.is_empty() && self.staff.images.is_empty() {
            return;
        }
        let images = std::mem::take(&mut self.staff.images);
        let text = match super::images::staff_outgoing(&raw, &images) {
            Ok((combined, _)) => combined,
            Err(err) => {
                self.staff.error = Some(error_message(err.to_owned()));
                cx.notify();
                return;
            }
        };
        let attached_wish = self.staff.ws.attached_wish_id.take();
        let area_id = attached_wish
            .as_deref()
            .and_then(|id| self.staff.ws.wishes.iter().find(|w| w.id == id))
            .and_then(|w| w.area_id.clone())
            .or_else(|| self.staff.ws.project_pulse_filter.clone());
        let intent =
            attached_wish.map(|wish_id| norma::protocol::MessageIntent::AttachWish { wish_id });
        input.update(cx, |s, cx| s.set_value("", window, cx));
        self.send_workspace_staff_message(text, intent, area_id, cx);
    }
}
