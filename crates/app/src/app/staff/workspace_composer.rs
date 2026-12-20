//! 中栏工作空间单会话底部输入框（圆角 22px、顶部渐隐遮罩、内嵌愿望芯片、目标项目选择器与停止/排队）。

use super::appearance::project_dot_color;
use super::*;
use gpui::{div, linear_color_stop, linear_gradient, prelude::*, px, rgba, Div, Focusable, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    input::Textarea,
    menu::{DropdownMenu, PopupMenuItem},
    Disableable, IconName, Sizable,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_workspace_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let input = self.staff.input.clone().expect("staff input initialized");
        let theme = self.staff_theme();
        let viewport_w = f32::from(window.viewport_size().width);
        let show_left = super::sidebar_width(window) > 0. && !self.staff.fullscreen;
        let in_content_drawer =
            self.staff.ws.right_mode == workspace_state::StaffRightPaneMode::ContentDrawer;
        let show_wide_right =
            viewport_w >= 1180.0 && !in_content_drawer && self.staff.ws.right_pane_open;
        let right_w = if show_wide_right {
            let reserved = if show_left { 270.0 + 48.0 } else { 36.0 };
            (viewport_w - reserved - 360.0).clamp(356.0, 436.0)
        } else if in_content_drawer {
            self.desktop_assistant_layout(window).right_space
        } else {
            0.0
        };
        let left_w = if show_left { 270.0 } else { 0.0 };
        let chat_col_w = (viewport_w - left_w - right_w - 48.0).max(320.0);
        let compact_controls = chat_col_w < 460.0;
        let show_hint = chat_col_w >= 680.0;
        let model_controls = self.render_staff_model_controls(compact_controls, window, cx);
        let queued = self.staff.ws.pending_wake.queued_count();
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
            .cloned();
        let can_send = super::images::staff_can_send(
            false,
            self.staff_image_uploads_active() > 0,
            &input.read(cx).value(),
            self.current_staff_images().len(),
        );
        let projects = self.workspace_projects_summary(cx);
        let selected_area = self
            .staff
            .ws
            .composer_target_area_id
            .clone()
            .or_else(|| self.staff.ws.project_pulse_filter.clone());
        let selected_project_name = selected_area
            .as_deref()
            .and_then(|id| projects.iter().find(|p| p.area_id == id))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| t("staff.composer.auto_project").to_owned());
        let selected_dot = selected_area.as_deref().and_then(|id| {
            projects
                .iter()
                .position(|p| p.area_id == id)
                .map(|i| project_dot_color(theme, i))
        });
        let entity = cx.weak_entity();
        let projects_menu = projects.clone();
        let cur_area = selected_area.clone();

        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(div().h(px(16.)).w_full().bg(linear_gradient(
                180.,
                linear_color_stop(rgba(with_alpha(theme.panel, 0)), 0.),
                linear_color_stop(rgba(theme.panel), 1.),
            )))
            .child(
                div().px(px(20.)).pb(px(18.)).child(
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
                        .child(
                            div()
                                .id("staff-ws-composer")
                                .debug_selector(|| "staff-ws-composer".into())
                                .border_1()
                                .border_color(rgba(if input.focus_handle(cx).is_focused(window) {
                                    theme.accent
                                } else {
                                    self.staff_line_strong()
                                }))
                                .rounded(px(22.))
                                .bg(rgba(theme.panel_high))
                                .pl(px(18.))
                                .pr(px(10.))
                                .pt(px(10.))
                                .pb(px(8.))
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .when_some(attached_wish, |c, wish| {
                                    c.child(
                                        div().flex().items_center().child(
                                            div()
                                                .px(px(10.))
                                                .py(px(3.))
                                                .rounded_full()
                                                .bg(rgba(self.staff_selected_bg()))
                                                .border_1()
                                                .border_color(rgba(self.staff_selected_line()))
                                                .flex()
                                                .items_center()
                                                .gap(px(6.))
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(rgba(theme.accent))
                                                        .child(tf(
                                                            "staff.chat.attached_wish",
                                                            &[("title", wish.title)],
                                                        )),
                                                )
                                                .child(
                                                    Button::new("staff-clear-attached-wish")
                                                        .custom(self.staff_link_style(cx))
                                                        .xsmall()
                                                        .w(px(18.))
                                                        .h(px(18.))
                                                        .p(px(0.))
                                                        .rounded_full()
                                                        .icon(IconName::Close)
                                                        .on_click(cx.listener(|app, _, _, cx| {
                                                            app.staff.ws.attached_wish_id = None;
                                                            cx.notify();
                                                        })),
                                                ),
                                        ),
                                    )
                                })
                                .when(!self.current_staff_images().is_empty(), |c| {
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
                                    div().w_full().min_h(px(34.)).max_h(px(120.)).child(
                                        Textarea::new(&input).appearance(false).text_size(px(14.)),
                                    ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .items_end()
                                        .justify_between()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .items_center()
                                                .flex_wrap()
                                                .gap(px(6.))
                                                .child(
                                                    Button::new("staff-ws-attach-image")
                                                        .debug_selector(|| {
                                                            "staff-ws-attach-image".into()
                                                        })
                                                        .custom(self.staff_image_attach_style(cx))
                                                        .with_size(px(32.))
                                                        .rounded_full()
                                                        .icon(IconName::Plus)
                                                        .tooltip(t("staff.attach_image"))
                                                        .disabled(
                                                            self.staff_image_uploads_active() > 0,
                                                        )
                                                        .on_click(cx.listener(|app, _, _, cx| {
                                                            app.pick_staff_image(cx)
                                                        })),
                                                )
                                                .children(model_controls)
                                                .when(!projects.is_empty(), |left| {
                                                    left.child(
                                                        Button::new("staff-composer-target-project")
                                                            .custom(self.staff_button_style(
                                                                selected_area.is_some(),
                                                                cx,
                                                            ))
                                                            .xsmall()
                                                            .h(px(26.))
                                                            .px(px(9.))
                                                            .rounded_full()
                                                            .border_1()
                                                            .border_color(rgba(self.staff_line()))
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(5.))
                                                                    .when_some(
                                                                        selected_dot,
                                                                        |r, dot| {
                                                                            r.child(
                                                                                div()
                                                                                    .size(px(6.))
                                                                                    .rounded_full()
                                                                                    .bg(rgba(dot)),
                                                                            )
                                                                        },
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .max_w(px(120.))
                                                                            .truncate()
                                                                            .text_size(px(11.))
                                                                            .child(
                                                                                selected_project_name,
                                                                            ),
                                                                    ),
                                                            )
                                                            .dropdown_caret(true)
                                                            .dropdown_menu(move |mut menu, _, _| {
                                                                let e0 = entity.clone();
                                                                menu = menu.item(
                                                                    PopupMenuItem::new(t(
                                                                        "staff.composer.auto_project",
                                                                    ))
                                                                    .checked(cur_area.is_none())
                                                                    .on_click(move |_, _, cx| {
                                                                        let _ = e0.update(
                                                                            cx,
                                                                            |app, cx| {
                                                                                app.staff
                                                                                    .ws
                                                                                    .composer_target_area_id =
                                                                                    None;
                                                                                cx.notify();
                                                                            },
                                                                        );
                                                                    }),
                                                                );
                                                                for p in &projects_menu {
                                                                    let id = p.area_id.clone();
                                                                    let e = entity.clone();
                                                                    menu = menu.item(
                                                                        PopupMenuItem::new(
                                                                            p.name.clone(),
                                                                        )
                                                                        .checked(
                                                                            cur_area.as_deref()
                                                                                == Some(id.as_str()),
                                                                        )
                                                                        .on_click(move |_, _, cx| {
                                                                            let _ = e.update(
                                                                                cx,
                                                                                |app, cx| {
                                                                                    app.staff
                                                                                        .ws
                                                                                        .composer_target_area_id =
                                                                                        Some(
                                                                                            id.clone(),
                                                                                        );
                                                                                    cx.notify();
                                                                                },
                                                                            );
                                                                        }),
                                                                    );
                                                                }
                                                                menu
                                                            }),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex_none()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .when(show_hint, |row| {
                                                    row.child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(rgba(theme.text_tertiary))
                                                            .child(t("staff.composer.hint")),
                                                    )
                                                })
                                                .when(self.staff.ws.generating, |row| {
                                                    let input_focus = input.focus_handle(cx);
                                                    row.child(
                                                        Button::new("staff-ws-stop")
                                                            .debug_selector(|| {
                                                                "staff-ws-stop".into()
                                                            })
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
                                                                    app.stop_workspace_staff_turn(
                                                                        cx,
                                                                    );
                                                                    if let Some(draft) =
                                                                        app.staff.drafts.remove("")
                                                                    {
                                                                        if let Some(inp) =
                                                                            app.staff.input.clone()
                                                                        {
                                                                            inp.update(
                                                                                cx,
                                                                                |s, cx| {
                                                                                    s.set_value(
                                                                                        draft,
                                                                                        window,
                                                                                        cx,
                                                                                    )
                                                                                },
                                                                            );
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
                                                        .on_click(cx.listener(
                                                            |app, _, window, cx| {
                                                                app.submit_workspace_composer(
                                                                    window, cx,
                                                                );
                                                            },
                                                        )),
                                                ),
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
        self.sync_staff_images_slot();
        if self.staff_image_uploads_active() > 0 {
            return;
        }
        let Some(input) = self.staff.input.clone() else {
            return;
        };
        let raw = input.read(cx).value().trim().to_owned();
        if raw.is_empty() && self.staff.images.is_empty() {
            return;
        }
        if self.desktop_workspace.active_id.is_none() {
            self.staff.error = Some(error_message("island.staff_no_workspace".into()));
            cx.notify();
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
        let attached_wish = self.staff.ws.attached_wish_id.take();
        let area_id = self
            .staff
            .ws
            .composer_target_area_id
            .clone()
            .or_else(|| {
                attached_wish
                    .as_deref()
                    .and_then(|id| self.staff.ws.wishes.iter().find(|w| w.id == id))
                    .and_then(|w| w.area_id.clone())
            })
            .or_else(|| self.staff.ws.project_pulse_filter.clone());
        let intent =
            attached_wish.map(|wish_id| norma::protocol::MessageIntent::AttachWish { wish_id });
        input.update(cx, |s, cx| s.set_value("", window, cx));
        self.send_workspace_staff_message(text, intent, area_id, cx);
    }
}
