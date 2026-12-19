//! 幕僚模态框与非打扰提示条：愿望完成二选一防呆框（D12/D23）、节点直派轻量确认框（D25）与 `norma present` Toast（D26）。

use super::workspace_state::StaffRightPaneMode;
use super::*;
use gpui::{div, prelude::*, px, rgba, Div, MouseButton, Stateful};
use norma::protocol::WishStatus;
use ui::component::{
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    Disableable, Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};

impl MultisoulApp {
    pub(super) fn render_wish_complete_modal(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let confirm = self.staff.ws.wish_complete_confirm.clone()?;
        let theme = self.staff_theme();
        let wish_stop = confirm.wish_id.clone();
        let wish_keep = confirm.wish_id.clone();

        Some(
            div()
                .id("staff-wish-complete-modal")
                .debug_selector(|| "staff-wish-complete-modal".into())
                .absolute()
                .inset_0()
                .bg(rgba(0x00000080))
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, _, _, cx| {
                        app.staff.ws.wish_complete_confirm = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .w(px(420.))
                        .p(px(20.))
                        .rounded(px(16.))
                        .bg(rgba(theme.panel))
                        .border_1()
                        .border_color(rgba(self.staff_line()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(div().text_size(px(15.)).font_semibold().child(tf(
                            "staff.wishes.complete_confirm_title",
                            &[("title", confirm.wish_title)],
                        )))
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(rgba(theme.text_secondary))
                                .child(tf(
                                    "staff.wishes.complete_confirm_body",
                                    &[("count", confirm.running_workers.to_string())],
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .child(
                                    Button::new("staff-wish-complete-stop")
                                        .custom(self.staff_danger_style(cx))
                                        .small()
                                        .h(px(34.))
                                        .rounded(px(10.))
                                        .label(t("staff.wishes.complete_stop_workers"))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.user_set_wish_status(
                                                &wish_stop,
                                                WishStatus::Done,
                                                true,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new("staff-wish-complete-keep")
                                        .custom(self.staff_primary_style(cx))
                                        .small()
                                        .h(px(34.))
                                        .rounded(px(10.))
                                        .label(t("staff.wishes.complete_keep_workers"))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.user_set_wish_status(
                                                &wish_keep,
                                                WishStatus::Done,
                                                false,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new("staff-wish-complete-cancel")
                                        .custom(self.staff_neutral_style(cx))
                                        .small()
                                        .h(px(32.))
                                        .rounded(px(10.))
                                        .label(t("staff.map.cancel"))
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.staff.ws.wish_complete_confirm = None;
                                            cx.notify();
                                        })),
                                ),
                        ),
                ),
        )
    }

    pub(super) fn render_node_dispatch_modal(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let confirm = self.staff.ws.node_dispatch_confirm.clone()?;
        let theme = self.staff_theme();
        let active_ws = self.desktop_workspace.active_id.as_deref();
        let areas: Vec<_> = self
            .desktop_workspace
            .areas
            .iter()
            .filter(|a| Some(a.desktop_workspace_id.as_str()) == active_ws)
            .cloned()
            .collect();
        let has_projects = !areas.is_empty();
        let selected_area_name = areas
            .iter()
            .find(|a| a.id == confirm.area_id)
            .map(|a| a.display_name.clone())
            .unwrap_or_else(|| t("staff.wishes.multi_project").to_owned());
        let entity = cx.weak_entity();
        let confirm_run = confirm.clone();

        Some(
            div()
                .id("staff-node-dispatch-modal")
                .debug_selector(|| "staff-node-dispatch-modal".into())
                .absolute()
                .inset_0()
                .bg(rgba(0x00000080))
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, _, _, cx| {
                        app.staff.ws.node_dispatch_confirm = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .w(px(440.))
                        .p(px(20.))
                        .rounded(px(16.))
                        .bg(rgba(theme.panel))
                        .border_1()
                        .border_color(rgba(self.staff_line()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(div().text_size(px(15.)).font_semibold().child(tf(
                            "staff.map.dispatch_modal_title",
                            &[("title", confirm.node_title.clone())],
                        )))
                        .when(!has_projects, |card| {
                            card.child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(rgba(theme.accent_warm))
                                    .child(t("staff.map.dispatch_no_project")),
                            )
                        })
                        .when(has_projects, |card| {
                            let cur_area = confirm.area_id.clone();
                            let cur_agent = confirm.agent.clone();
                            let agent_entity = entity.clone();
                            card.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(rgba(theme.text_secondary))
                                            .child(t("staff.map.dispatch_project")),
                                    )
                                    .child(
                                        Button::new("staff-dispatch-area-picker")
                                            .custom(self.staff_neutral_style(cx))
                                            .small()
                                            .h(px(30.))
                                            .px(px(10.))
                                            .rounded(px(8.))
                                            .label(selected_area_name)
                                            .dropdown_caret(true)
                                            .dropdown_menu(move |mut menu, _, _| {
                                                for area in &areas {
                                                    let id = area.id.clone();
                                                    let e = entity.clone();
                                                    menu = menu.item(
                                                        PopupMenuItem::new(
                                                            area.display_name.clone(),
                                                        )
                                                        .checked(cur_area == id)
                                                        .on_click(move |_, _, cx| {
                                                            let _ = e.update(cx, |app, cx| {
                                                                if let Some(c) = app
                                                                    .staff
                                                                    .ws
                                                                    .node_dispatch_confirm
                                                                    .as_mut()
                                                                {
                                                                    c.area_id = id.clone();
                                                                }
                                                                cx.notify();
                                                            });
                                                        }),
                                                    );
                                                }
                                                menu
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(rgba(theme.text_secondary))
                                            .child(t("staff.map.dispatch_agent")),
                                    )
                                    .child(
                                        Button::new("staff-dispatch-engine-picker")
                                            .custom(self.staff_neutral_style(cx))
                                            .small()
                                            .h(px(30.))
                                            .px(px(10.))
                                            .rounded(px(8.))
                                            .label(cur_agent.clone())
                                            .dropdown_caret(true)
                                            .dropdown_menu(move |mut menu, _, _| {
                                                for eng in
                                                    ["claude", "codex", "opencode", "antigravity"]
                                                {
                                                    let e = agent_entity.clone();
                                                    menu = menu.item(
                                                        PopupMenuItem::new(eng)
                                                            .checked(cur_agent == eng)
                                                            .on_click(move |_, _, cx| {
                                                                let _ = e.update(cx, |app, cx| {
                                                                    if let Some(c) = app
                                                                        .staff
                                                                        .ws
                                                                        .node_dispatch_confirm
                                                                        .as_mut()
                                                                    {
                                                                        c.agent = eng.to_owned();
                                                                    }
                                                                    cx.notify();
                                                                });
                                                            }),
                                                    );
                                                }
                                                menu
                                            }),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .p(px(10.))
                                .rounded(px(10.))
                                .bg(rgba(theme.panel_high))
                                .text_size(px(12.))
                                .text_color(rgba(theme.text_secondary))
                                .child(confirm.prompt),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    Button::new("staff-dispatch-cancel")
                                        .custom(self.staff_neutral_style(cx))
                                        .small()
                                        .h(px(32.))
                                        .px(px(12.))
                                        .rounded(px(8.))
                                        .label(t("staff.map.cancel"))
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.staff.ws.node_dispatch_confirm = None;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("staff-dispatch-confirm")
                                        .debug_selector(|| "staff-dispatch-confirm".into())
                                        .custom(self.staff_primary_style(cx))
                                        .small()
                                        .h(px(32.))
                                        .px(px(14.))
                                        .rounded(px(8.))
                                        .disabled(!has_projects || confirm_run.area_id.is_empty())
                                        .label(t("staff.map.dispatch_confirm"))
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.dispatch_workspace_node_directly(
                                                confirm_run.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                ),
        )
    }

    pub(super) fn render_present_toast(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let toast = self.staff.ws.present_toast.as_ref()?;
        if toast.created_at.elapsed() > std::time::Duration::from_secs(12) {
            return None;
        }
        let theme = self.staff_theme();
        Some(
            div()
                .id("staff-present-toast")
                .debug_selector(|| "staff-present-toast".into())
                .absolute()
                .bottom(px(18.))
                .right(px(18.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(12.))
                .bg(rgba(theme.panel_high))
                .border_1()
                .border_color(rgba(theme.accent_cyan))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().text_size(px(12.5)).child(tf(
                    "staff.right.present_toast_title",
                    &[("title", toast.title.clone())],
                )))
                .child(
                    Button::new("staff-present-toast-view")
                        .custom(self.staff_primary_style(cx))
                        .xsmall()
                        .h(px(26.))
                        .px(px(10.))
                        .rounded_full()
                        .label(t("staff.right.present_toast_view"))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.staff.ws.present_toast = None;
                            app.switch_staff_right_mode(StaffRightPaneMode::ContentDrawer, cx);
                            app.desktop_workspace.drawers.right_open = true;
                            app.desktop_workspace.drawer_motion.retarget(true);
                            app.load_selected_desktop_content(cx);
                            app.wake_animation_frame_loop();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("staff-present-toast-dismiss")
                        .custom(self.staff_link_style(cx))
                        .xsmall()
                        .h(px(26.))
                        .px(px(8.))
                        .label(t("staff.right.present_toast_dismiss"))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.staff.ws.present_toast = None;
                            cx.notify();
                        })),
                ),
        )
    }
}
