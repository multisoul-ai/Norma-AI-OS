use super::archive::StaffArchiveNotice;
use super::*;
use gpui::{div, prelude::*, px, rgba, ClickEvent, Div};
use ui::component::button::{Button, ButtonVariants};
use ui::i18n::text as t;

impl MultisoulApp {
    pub(super) fn show_staff_toast(
        &mut self,
        text: ui::i18n::LocalizedText,
        undo: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.show_staff_toast_with(text, undo, None, cx);
    }

    pub(super) fn show_staff_toast_with(
        &mut self,
        text: ui::i18n::LocalizedText,
        undo: Option<String>,
        undo_worker: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        self.show_staff_notice(text, undo, undo_worker, None, cx);
    }

    pub(crate) fn show_staff_wish_toast(
        &mut self,
        text: ui::i18n::LocalizedText,
        undo_wish: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.show_staff_notice(text, None, None, undo_wish, cx);
    }

    fn show_staff_notice(
        &mut self,
        text: ui::i18n::LocalizedText,
        undo: Option<String>,
        undo_worker: Option<(String, String)>,
        undo_wish: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.desktop_host.clone() {
            let _ = host.update(cx, |host, cx| {
                host.show_staff_notice(text, undo, undo_worker, undo_wish, cx)
            });
            return;
        }
        self.staff.toast_generation = self.staff.toast_generation.wrapping_add(1);
        let generation = self.staff.toast_generation;
        let seconds = if undo.is_some() || undo_worker.is_some() || undo_wish.is_some() {
            8
        } else {
            3
        };
        self.staff.toast = Some(StaffToast {
            text,
            undo_task: undo,
            undo_worker,
            undo_wish,
            generation,
        });
        self.notify_staff(cx);
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(seconds))
                .await;
            let _ = app.update(cx, |app, cx| {
                if app
                    .staff
                    .toast
                    .as_ref()
                    .is_some_and(|toast| toast.generation == generation)
                {
                    app.staff.toast = None;
                    app.notify_staff(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn staff_archive_toast(&mut self, cx: &mut Context<Self>) -> Div {
        let Some(toast) = self.staff.toast.clone() else {
            return div();
        };
        let generation = toast.generation;
        let (undo, undo_worker, undo_wish) = (toast.undo_task, toast.undo_worker, toast.undo_wish);
        let (background, foreground, action) = if self.theme.is_light() {
            (0x313033ff, 0xf4eff4ff, 0xd3e3fdff)
        } else {
            (0xe3e3e3ff, 0x1f1f1fff, 0x0842a0ff)
        };
        let action_label = if undo_wish.is_some() {
            t("staff.wishes.restore_action")
        } else {
            t("staff.undo")
        };
        div()
            .absolute()
            .bottom(px(24.))
            .left_0()
            .right_0()
            .px(px(16.))
            .flex()
            .justify_center()
            .child(
                div()
                    .id("staff-archive-toast")
                    .debug_selector(|| "staff-archive-toast".into())
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .max_w(px(640.))
                    .px(px(16.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(rgba(background))
                    .text_color(rgba(foreground))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .whitespace_normal()
                            .line_clamp(2)
                            .child(toast.text),
                    )
                    .when(
                        undo.is_some() || undo_worker.is_some() || undo_wish.is_some(),
                        |row| {
                            row.child(
                                Button::new("staff-archive-undo")
                                    .debug_selector(|| "staff-archive-undo".into())
                                    .custom(
                                        ui::component::button::ButtonCustomVariant::new(cx)
                                            .color(rgba(0x00000000).into())
                                            .foreground(rgba(action).into())
                                            .hover(rgba(ui::icons::with_alpha(action, 36)).into())
                                            .active(rgba(ui::icons::with_alpha(action, 56)).into()),
                                    )
                                    .flex_none()
                                    .h(px(32.))
                                    .px(px(12.))
                                    .rounded(px(16.))
                                    .text_size(px(13.))
                                    .label(action_label)
                                    .on_click(cx.listener(
                                        move |app, _: &ClickEvent, window, cx| {
                                            if app
                                                .staff
                                                .toast
                                                .as_ref()
                                                .is_none_or(|t| t.generation != generation)
                                            {
                                                return;
                                            }
                                            app.staff.toast = None;
                                            if let Some(wish_id) = undo_wish.clone() {
                                                app.user_restore_wish(wish_id, cx);
                                                return;
                                            }
                                            if let Some((task_id, dispatch_id)) =
                                                undo_worker.clone()
                                            {
                                                app.restore_staff_worker(
                                                    task_id,
                                                    dispatch_id,
                                                    window,
                                                    cx,
                                                );
                                                return;
                                            }
                                            if let Some(id) = undo.clone() {
                                                app.request_staff_archive(
                                                    id,
                                                    false,
                                                    StaffArchiveNotice::Undone,
                                                    window,
                                                    cx,
                                                );
                                            }
                                        },
                                    )),
                            )
                        },
                    ),
            )
    }
}
