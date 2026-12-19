//! 桌面工作空间幕僚顶部项目脉冲条（全部项目、休眠态标识、活跃 Worker 数、软重置与右栏开关）。

use super::*;
use gpui::{div, prelude::*, px, rgba, svg, Div, Stateful, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_staff_pulse_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let projects = self.workspace_projects_summary(cx);
        let filter = self.staff.ws.project_pulse_filter.clone();
        let narrow = f32::from(window.viewport_size().width) < 1180.0;
        let right_active = if narrow {
            self.staff.ws.narrow_drawer_open
        } else {
            self.staff.ws.right_mode == workspace_state::StaffRightPaneMode::Staff
                && self.staff.ws.right_pane_open
        };
        let total_workers: usize = projects.iter().map(|p| p.active_workers).sum();
        let total_questions: usize = projects.iter().map(|p| p.pending_questions).sum();

        let mut pills = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .overflow_x_hidden();

        if projects.is_empty() {
            pills = pills.child(
                div()
                    .debug_selector(|| "staff-pulse-empty".into())
                    .text_size(px(12.))
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.pulse.empty")),
            );
        } else {
            let all_selected = filter.is_none();
            let mut all_label = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .child(t("staff.pulse.all_projects"));
            if total_workers > 0 {
                all_label = all_label.child(
                    div()
                        .px(px(5.))
                        .rounded_full()
                        .bg(rgba(with_alpha(theme.accent_cyan, 36)))
                        .text_size(px(10.))
                        .text_color(rgba(theme.accent_cyan))
                        .child(tf(
                            "staff.pulse.workers",
                            &[("count", total_workers.to_string())],
                        )),
                );
            }
            if total_questions > 0 {
                all_label = all_label.child(
                    div()
                        .size(px(6.))
                        .rounded_full()
                        .bg(rgba(theme.accent_warm)),
                );
            }
            pills = pills.child(
                Button::new("staff-pulse-all")
                    .debug_selector(|| "staff-pulse-all".into())
                    .custom(self.staff_button_style(all_selected, cx))
                    .small()
                    .h(px(28.))
                    .px(px(10.))
                    .rounded_full()
                    .child(all_label)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.staff.ws.project_pulse_filter = None;
                        cx.notify();
                    })),
            );

            for proj in projects {
                let selected = filter.as_deref() == Some(proj.area_id.as_str());
                let area_id = proj.area_id.clone();
                let btn_id = format!("staff-pulse-project-{}", proj.area_id);
                let sel_id = btn_id.clone();
                let mut inner = div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(12.))
                    .child(div().size(px(6.)).rounded_full().bg(rgba(
                        if proj.pending_questions > 0 {
                            theme.accent_warm
                        } else if proj.active_workers > 0 {
                            theme.accent_cyan
                        } else if proj.loaded {
                            theme.success
                        } else {
                            theme.text_tertiary
                        },
                    )))
                    .child(div().max_w(px(120.)).truncate().child(proj.name.clone()));
                if !proj.loaded {
                    inner = inner.child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgba(theme.text_tertiary))
                            .child(t("staff.pulse.dormant")),
                    );
                } else if proj.active_workers > 0 {
                    inner = inner.child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgba(theme.accent_cyan))
                            .child(proj.active_workers.to_string()),
                    );
                }
                pills = pills.child(
                    Button::new(gpui::SharedString::from(btn_id))
                        .debug_selector(move || sel_id.clone())
                        .custom(self.staff_button_style(selected, cx))
                        .small()
                        .h(px(28.))
                        .px(px(10.))
                        .rounded_full()
                        .child(inner)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if app.staff.ws.project_pulse_filter.as_deref()
                                == Some(area_id.as_str())
                            {
                                app.staff.ws.project_pulse_filter = None;
                            } else {
                                app.staff.ws.project_pulse_filter = Some(area_id.clone());
                            }
                            cx.notify();
                        })),
                );
            }
        }

        let turns = self.staff.ws.session_meta.as_ref().map_or(0, |m| m.round);
        let controls = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .when(turns > 0, |row| {
                row.child(
                    div()
                        .px(px(8.))
                        .py(px(3.))
                        .rounded_full()
                        .bg(rgba(with_alpha(theme.text_primary, 14)))
                        .text_size(px(11.))
                        .text_color(rgba(theme.text_secondary))
                        .child(if turns == 1 {
                            t("staff.chat.session_turns_one").to_owned()
                        } else {
                            tf("staff.chat.session_turns", &[("count", turns.to_string())])
                        }),
                )
            })
            .child(
                Button::new("staff-soft-reset")
                    .debug_selector(|| "staff-soft-reset".into())
                    .custom(self.staff_button_style(false, cx))
                    .small()
                    .h(px(28.))
                    .px(px(10.))
                    .rounded_full()
                    .label(t("staff.chat.soft_reset"))
                    .tooltip(t("staff.chat.soft_reset_tip"))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.user_soft_reset_workspace_staff(cx);
                    })),
            )
            .child(
                Button::new("staff-toggle-right-pane")
                    .debug_selector(|| "staff-toggle-right-pane".into())
                    .custom(self.staff_button_style(right_active, cx))
                    .small()
                    .w(px(30.))
                    .h(px(28.))
                    .p(px(0.))
                    .rounded(px(8.))
                    .child(
                        div().flex().items_center().justify_center().child(
                            svg()
                                .path(if right_active {
                                    "icons/panel-right-close.svg"
                                } else {
                                    "icons/panel-right-open.svg"
                                })
                                .w(px(16.))
                                .h(px(16.))
                                .text_color(rgba(if right_active {
                                    theme.accent_cyan
                                } else {
                                    theme.text_primary
                                })),
                        ),
                    )
                    .tooltip(t("staff.right.toggle_pane"))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        let is_narrow = f32::from(window.viewport_size().width) < 1180.0;
                        if app.staff.ws.right_mode
                            == workspace_state::StaffRightPaneMode::ContentDrawer
                        {
                            app.switch_staff_right_mode(
                                workspace_state::StaffRightPaneMode::Staff,
                                cx,
                            );
                            if is_narrow {
                                app.staff.ws.narrow_drawer_open = true;
                            } else {
                                app.staff.ws.right_pane_open = true;
                            }
                        } else if is_narrow {
                            app.staff.ws.narrow_drawer_open = !app.staff.ws.narrow_drawer_open;
                        } else {
                            app.staff.ws.right_pane_open = !app.staff.ws.right_pane_open;
                        }
                        cx.notify();
                    })),
            );

        div()
            .id("staff-pulse-bar")
            .debug_selector(|| "staff-pulse-bar".into())
            .flex_none()
            .h(px(42.))
            .px(px(12.))
            .border_b_1()
            .border_color(rgba(self.staff_line()))
            .bg(rgba(theme.panel))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(pills)
            .child(controls)
    }
}
