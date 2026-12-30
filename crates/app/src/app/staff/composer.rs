use super::images::staff_can_send;
use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Focusable, Stateful, Window};
use ui::component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    input::{InputEvent, Textarea},
    tooltip::Tooltip,
    Disableable, IconName, Sizable,
};
use ui::i18n::text as t;

impl MultisoulApp {
    pub(super) fn ensure_staff_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_proposal_model_lists(cx);
        self.ensure_staff_model_picker_focus(cx);
        if self.staff.input.is_none() {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx).auto_grow(2, 7).placeholder(
                    ui::i18n::input_placeholder("staff.message_placeholder", window, cx),
                )
            });
            let mut has_text = false;
            cx.subscribe_in(
                &input,
                window,
                move |app, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        app.persist_inputs(cx);
                        let slash_changed = app.sync_staff_slash_menu(input, cx);
                        let next = !input.read(cx).value().trim().is_empty();
                        if next == has_text && !slash_changed {
                            return;
                        }
                        has_text = next;
                    }
                    app.notify_staff(cx);
                },
            )
            .detach();
            self.staff.input = Some(input);
        }
        if self.staff.search.is_none() {
            let search = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(ui::i18n::input_placeholder("staff.search", window, cx))
                    .validate(|value, _| !value.contains(['\n', '\r']))
            });
            cx.subscribe(&search, |app, search, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    app.staff.query = search.read(cx).value().to_string();
                    app.notify_staff(cx);
                }
            })
            .detach();
            self.staff.search = Some(search);
        }
    }

    pub(super) fn staff_composer(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let input = self.staff.input.as_ref().expect("staff input initialized");
        let theme = self.staff_theme();
        let running_task = self
            .staff
            .selected
            .as_ref()
            .and_then(|id| self.staff.tasks.get(id))
            .filter(|task| task.has_running_reply());
        let stop = running_task.map(|task| {
            let input_focus = input.focus_handle(cx);
            let (id, round) = (task.id.clone(), task.round);
            Button::new("staff-stop")
                .debug_selector(|| "staff-stop".into())
                .custom(self.staff_neutral_style(cx))
                .with_size(px(34.))
                .size(px(34.))
                .rounded_full()
                .child(
                    div()
                        .size(px(11.))
                        .rounded(px(2.))
                        .bg(rgba(theme.text_primary)),
                )
                .map(self.composer_hint(t("staff.stop_generation")))
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.stop_staff_turn(&id, round);
                    input_focus.focus(window, cx);
                }))
        });
        let panel = self
            .staff_input_panel("staff-composer", None, window, cx)
            .child(self.staff_editor(self.staff.busy, Self::send_staff_message, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(self.staff_attach_button("staff-attach-image", self.staff.busy, cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .children(stop)
                            .child(
                                self.staff_send_button("staff-send", self.staff.busy, cx)
                                    .map(self.composer_hint(t("staff.send")))
                                    .size(px(34.))
                                    .on_click(cx.listener(Self::send_staff_message_click)),
                            ),
                    ),
            );
        div().px(px(20.)).pt(px(8.)).pb(px(24.)).flex_none().child(
            div()
                .max_w(px(760.))
                .mx_auto()
                .flex()
                .flex_col()
                .child(panel),
        )
    }

    pub(super) fn staff_input_panel(
        &self,
        id: &'static str,
        chat_width: Option<f32>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let input = self.staff.input.as_ref().expect("staff input initialized");
        let focused = input.focus_handle(cx).is_focused(window);
        div()
            .id(id)
            .debug_selector(move || id.into())
            .border_1()
            .border_color(rgba(if focused {
                theme.accent
            } else {
                self.staff_line()
            }))
            .rounded(px(20.))
            .bg(rgba(theme.panel_high))
            .px(px(8.))
            .pt(px(12.))
            .pb(px(7.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(!self.current_staff_images().is_empty(), |panel| {
                panel.child(self.staff_image_chips(chat_width, window, cx))
            })
    }

    // 仅在正文里拦截发送和粘贴，保留附件和菜单按钮自身的 Enter 行为。
    pub(super) fn staff_editor(
        &self,
        disabled: bool,
        submit: fn(&mut Self, &mut Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> Div {
        let input = self.staff.input.as_ref().expect("staff input initialized");
        div()
            .w_full()
            .min_w_0()
            .debug_selector(|| "staff-composer-editor".into())
            .capture_key_down(cx.listener(|app, event: &gpui::KeyDownEvent, window, cx| {
                if app.handle_slash_menu_key_down(event, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(
                |app, _: &ui::component::input::IndentInline, window, cx| {
                    if app.accept_highlighted_slash_item(window, cx) {
                        cx.stop_propagation();
                    }
                },
            ))
            .capture_action(
                cx.listener(|app, _: &ui::component::input::MoveDown, _, cx| {
                    if app.step_staff_slash_menu(1, cx) {
                        cx.stop_propagation();
                    }
                }),
            )
            .capture_action(cx.listener(|app, _: &ui::component::input::MoveUp, _, cx| {
                if app.step_staff_slash_menu(-1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|app, _: &ui::component::input::Escape, _, cx| {
                if app.dismiss_staff_slash_menu(cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(
                move |app, action: &ui::component::input::Enter, window, cx| {
                    if !action.shift {
                        submit(app, window, cx);
                        cx.stop_propagation();
                    }
                },
            ))
            .capture_action(cx.listener(|app, _: &ui::component::input::Paste, _, cx| {
                if app.paste_staff_clipboard_image(cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                Textarea::new(input)
                    .appearance(false)
                    .xsmall()
                    .text_size(px(14.))
                    .text_color(rgba(self.staff_theme().text_primary))
                    .disabled(disabled),
            )
    }

    // 通用 popover 在部分主题下半透明，悬停提示需要遮住下层文字。
    pub(super) fn composer_hint(
        &self,
        text: impl Into<gpui::SharedString>,
    ) -> impl FnOnce(Button) -> Button {
        let theme = self.staff_theme();
        let text = text.into();
        move |mut button| {
            button = button.accessibility_label(text.clone());
            button.interactivity().tooltip(move |window, cx| {
                Tooltip::new(text.clone())
                    .bg(rgba(theme.panel))
                    .text_color(rgba(theme.text_primary))
                    .m_0()
                    .mx(px(18.))
                    .mt(px(18.))
                    .build(window, cx)
            });
            button
        }
    }

    pub(super) fn staff_attach_button(
        &self,
        id: &'static str,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .debug_selector(move || id.into())
            .custom(self.staff_button_style(false, cx))
            .with_size(px(24.))
            .size(px(32.))
            .rounded_full()
            .icon(IconName::Plus)
            .map(self.composer_hint(t("staff.attach_image")))
            .disabled(busy || self.staff_image_uploads_active() > 0)
            .on_click(cx.listener(|app, _, _, cx| app.pick_staff_image(cx)))
    }

    pub(super) fn staff_send_button(
        &self,
        id: &'static str,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let input = self.staff.input.as_ref().expect("staff input initialized");
        let uploads_busy = self.staff_image_uploads_active() > 0;
        let has_selected_skill = self.desktop_workspace.active_id.is_some()
            && self.staff.ws.slash.selected_skill.is_some();
        let can_send = (!busy && !uploads_busy && has_selected_skill)
            || staff_can_send(
                busy,
                uploads_busy,
                &input.read(cx).value(),
                self.current_staff_images().len(),
            );
        let theme = self.staff_theme();
        let style = ButtonCustomVariant::new(cx)
            .color(rgba(theme.text_primary).into())
            .foreground(rgba(theme.panel).into())
            .hover(rgba(ui::icons::with_alpha(theme.text_primary, 220)).into())
            .active(rgba(ui::icons::with_alpha(theme.text_primary, 185)).into());
        Button::new(id)
            .debug_selector(move || id.into())
            .custom(style)
            .with_size(px(23.))
            .size(px(30.))
            .rounded_full()
            .icon(IconName::ArrowUp)
            .disabled(!can_send)
    }
}
