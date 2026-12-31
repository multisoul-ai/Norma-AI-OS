//! 工作空间幕僚输入框、愿望关联和发送队列。

use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Focusable, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    IconName, Sizable,
};
use ui::i18n::{format as tf, text as t};

impl MultisoulApp {
    pub(super) fn render_workspace_composer(
        &mut self,
        chat_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.staff_theme();
        let ws = &self.staff.ws;
        let parent = ws.chat_wish().map(|w| w.id.as_str());
        let queued = ws
            .pending_wake
            .queued_inputs
            .iter()
            .filter(|q| {
                !matches!(
                    q.intent,
                    Some(norma::protocol::MessageIntent::ExplainNode { .. })
                ) && q.intent.as_ref().and_then(|i| i.wish_id()) == parent
            })
            .count();
        let recovered = ws
            .drafts
            .saved
            .pending
            .iter()
            .enumerate()
            .find(|(_, (q, _))| {
                !matches!(
                    q.intent,
                    Some(norma::protocol::MessageIntent::ExplainNode { .. })
                ) && q.intent.as_ref().and_then(|i| i.wish_id()) == parent
            })
            .map(|(i, (q, _))| (i, q.clone(), ws.drafts.saved.session.clone()));
        let attached_wish = self
            .staff
            .ws
            .attached_wish_id
            .as_deref()
            .filter(|id| !self.staff.ws.wish_unavailable(id))
            .and_then(|id| {
                self.staff
                    .ws
                    .wishes
                    .iter()
                    .find(|w| w.id == id && w.status != norma::protocol::WishStatus::Archived)
            })
            .map(|wish| wish.title.clone());

        let selected_skill_chip = self.render_selected_skill_chip(cx);
        let slash_menu = self.render_staff_slash_menu(chat_width, window, cx);
        let panel = self
            .staff_input_panel("staff-ws-composer", Some(chat_width), window, cx)
            .when_some(attached_wish, |panel, title| {
                panel.child(self.attached_wish_chip(title, cx))
            })
            .when_some(selected_skill_chip, |panel, chip| panel.child(chip))
            .child(div().pl(px(13.)).child(self.staff_editor(
                false,
                Self::submit_workspace_composer,
                cx,
            )))
            .child(self.workspace_composer_toolbar(chat_width, window, cx));
        div().flex_none().flex().flex_col().pt(px(16.)).child(
            div().pb(px(25.)).child(
                div()
                    .relative()
                    .max_w(px(760.))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .when_some(recovered, |wrap, (idx, original, session)| {
                        wrap.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(original.text.clone()),
                                )
                                .child(
                                    Button::new("resume-queued")
                                        .custom(self.staff_neutral_style(cx))
                                        .xsmall()
                                        .label(t("staff.matter.resume_queue"))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            let ws = &app.staff.ws;
                                            if ws.slash.clearing_conversation
                                                || ws.drafts.saved.session != session
                                                || ws.drafts.saved.pending.get(idx).map(|p| &p.0)
                                                    != Some(&original)
                                                || ws.chat_wish().map(|w| w.id.as_str())
                                                    != original
                                                        .intent
                                                        .as_ref()
                                                        .and_then(|i| i.wish_id())
                                            {
                                                return;
                                            }
                                            let (q, prefs) =
                                                app.staff.ws.drafts.saved.pending.remove(idx);
                                            app.send_workspace_staff_message_with_prefs(
                                                q.text,
                                                q.intent,
                                                q.area_id,
                                                Some(prefs),
                                                Some(q.request_id),
                                                cx,
                                            );
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
                    .when(queued > 0, |wrap| {
                        wrap.child(
                            div()
                                .id("staff-queued-banner")
                                .debug_selector(|| "staff-queued-banner".into())
                                .px(px(12.))
                                .py(px(5.))
                                .rounded(px(10.))
                                .bg(rgba(self.staff_selected_bg()))
                                .border_1()
                                .border_color(rgba(self.staff_selected_line()))
                                .text_size(px(11.5))
                                .text_color(rgba(theme.accent))
                                .child(tf(
                                    "staff.chat.queued_badge",
                                    &[("count", queued.to_string())],
                                )),
                        )
                    })
                    .child(panel)
                    .children(slash_menu),
            ),
        )
    }

    fn attached_wish_chip(&self, title: String, cx: &mut Context<Self>) -> Div {
        let label = tf("staff.chat.attached_wish", &[("title", title)]);
        div().flex().min_w_0().px(px(4.)).child(
            div()
                .flex()
                .items_center()
                .min_w_0()
                .max_w_full()
                .gap(px(6.))
                .pl(px(9.))
                .pr(px(3.))
                .py(px(2.))
                .rounded(px(8.))
                .bg(rgba(self.staff_selected_bg()))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgba(self.staff_theme().accent))
                        .child(label),
                )
                .child(
                    Button::new("staff-clear-attached-wish")
                        .debug_selector(|| "staff-clear-attached-wish".into())
                        .custom(self.staff_link_style(cx))
                        .xsmall()
                        .rounded_full()
                        .icon(IconName::Close)
                        .map(self.composer_hint(t("staff.chat.clear_attached")))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.staff.ws.attached_wish_id = None;
                            cx.notify();
                        })),
                ),
        )
    }

    fn workspace_composer_toolbar(
        &mut self,
        chat_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let compact = chat_width < 416.;
        let controls = self.render_staff_model_controls(compact, window, cx);
        let send = self
            .staff_send_button("staff-ws-send", false, cx)
            .map(self.composer_hint(t("staff.composer.hint")))
            .accessibility_label(t("staff.send"))
            .on_click(cx.listener(|app, _, window, cx| app.submit_workspace_composer(window, cx)));
        let left = div()
            .flex()
            .items_center()
            .flex_none()
            .gap(px(2.))
            .child(self.staff_attach_button("staff-ws-attach-image", false, cx))
            .child(
                div()
                    .rounded(px(7.))
                    .bg(rgba(0xffffff0e))
                    .children(self.composer_project_menu(chat_width, window, cx)),
            );
        let right = div()
            .flex()
            .items_center()
            .flex_none()
            .ml_auto()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .rounded(px(7.))
                    .bg(rgba(0xffffff0e))
                    .children(controls),
            )
            .when(
                self.staff.ws.generating
                    && self.staff.ws.explanation().is_none()
                    && self.staff.ws.active_turn_wish_id.as_deref()
                        == self.staff.ws.chat_wish().map(|w| w.id.as_str()),
                |row| {
                    row.child(
                        Button::new("staff-ws-stop")
                            .debug_selector(|| "staff-ws-stop".into())
                            .custom(self.staff_neutral_style(cx))
                            .size(px(30.))
                            .p_0()
                            .rounded_full()
                            .child(
                                div()
                                    .size(px(10.))
                                    .rounded(px(2.))
                                    .bg(rgba(self.staff_theme().text_primary)),
                            )
                            .map(self.composer_hint(t("staff.stop_generation")))
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.stop_workspace_staff_turn(cx);
                                if let Some(input) = app.staff.input.clone() {
                                    input.focus_handle(cx).focus(window, cx);
                                }
                            })),
                    )
                },
            )
            .child(send);
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(left)
            .child(right)
    }

    pub(super) fn submit_workspace_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.accept_highlighted_slash_item(window, cx) {
            return;
        }
        self.sync_staff_images_slot();
        if self.staff_image_uploads_active() > 0 {
            return;
        }
        let Some(input) = self.staff.input.clone() else {
            return;
        };
        let raw = input.read(cx).value().trim().to_owned();
        if raw.is_empty()
            && self.staff.images.is_empty()
            && self.staff.ws.slash.selected_skill.is_none()
        {
            return;
        }
        if self.desktop_workspace.active_id.is_none() {
            self.staff.error = Some(error_message("island.staff_no_workspace".into()));
            cx.notify();
            return;
        }
        if self.try_submit_workspace_slash_or_skill(&raw, window, cx) {
            return;
        }
        let text = match super::images::staff_outgoing(&raw, &self.staff.images) {
            Ok((combined, _)) => combined,
            Err(err) => {
                self.staff.error = Some(error_message(err.to_owned()));
                cx.notify();
                return;
            }
        };
        if self
            .staff
            .ws
            .attached_wish_id
            .as_deref()
            .is_some_and(|id| self.staff.ws.wish_unavailable(id))
        {
            self.staff.ws.attached_wish_id = None;
            cx.notify();
            return;
        }
        self.staff.images.clear();
        let attached_wish = self
            .staff
            .ws
            .attached_wish_id
            .take()
            .or_else(|| self.staff.ws.chat_wish().map(|w| w.id.clone()));
        let area_id = match &attached_wish {
            Some(id) => self
                .staff
                .ws
                .wishes
                .iter()
                .find(|w| &w.id == id)
                .and_then(|w| w.area_id.clone()),
            None => self
                .staff
                .ws
                .composer_target_area_id
                .clone()
                .or_else(|| self.staff.ws.project_pulse_filter.clone()),
        };
        let intent =
            attached_wish.map(|wish_id| norma::protocol::MessageIntent::AttachWish { wish_id });
        input.update(cx, |s, cx| s.set_value("", window, cx));
        self.send_workspace_staff_message(text, intent, area_id, cx);
    }
}
