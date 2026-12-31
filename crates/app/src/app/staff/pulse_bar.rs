//! 桌面工作空间幕僚顶部项目脉冲条与项目透镜条（嵌入中栏浮卡顶部，贴合 Wayfinder 视觉规范）。

use super::appearance::project_dot_color;
use super::*;
use gpui::{div, prelude::*, px, rgba, svg, Div, Stateful, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    IconName, Sizable, StyledExt,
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
            .flex_wrap();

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
                .gap(px(5.))
                .text_size(px(11.5))
                .font_medium()
                .child(t("staff.pulse.all_projects"));
            if total_workers > 0 {
                all_label = all_label.child(
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded_full()
                        .bg(rgba(with_alpha(theme.accent_cyan, 34)))
                        .text_size(px(9.5))
                        .font_semibold()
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
                        .px(px(5.))
                        .py(px(1.))
                        .rounded_full()
                        .bg(rgba(with_alpha(theme.accent_warm, 34)))
                        .text_size(px(9.5))
                        .font_semibold()
                        .text_color(rgba(theme.accent_warm))
                        .child(total_questions.to_string()),
                );
            }
            pills = pills.child(
                Button::new("staff-pulse-all")
                    .debug_selector(|| "staff-pulse-all".into())
                    .custom(self.staff_button_style(all_selected, cx))
                    .small()
                    .h(px(26.))
                    .px(px(9.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(if all_selected {
                        self.staff_selected_line()
                    } else {
                        self.staff_line()
                    }))
                    .child(all_label)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.staff.ws.project_pulse_filter = None;
                        cx.notify();
                    })),
            );

            for (idx, proj) in projects.iter().enumerate() {
                let selected = filter.as_deref() == Some(proj.area_id.as_str());
                let area_id = proj.area_id.clone();
                let btn_id = format!("staff-pulse-project-{}", proj.area_id);
                let sel_id = btn_id.clone();
                let dot_color = if proj.loaded {
                    project_dot_color(theme, idx)
                } else {
                    theme.text_tertiary
                };
                let mut inner = div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(11.5))
                    .child(div().size(px(7.)).rounded_full().bg(rgba(dot_color)))
                    .child(div().max_w(px(116.)).truncate().child(proj.name.clone()));
                if proj.pending_questions > 0 {
                    inner = inner.child(
                        div()
                            .px(px(4.5))
                            .py(px(1.))
                            .rounded_full()
                            .bg(rgba(with_alpha(theme.accent_warm, 36)))
                            .text_size(px(9.5))
                            .font_semibold()
                            .text_color(rgba(theme.accent_warm))
                            .child(proj.pending_questions.to_string()),
                    );
                } else if proj.active_workers > 0 {
                    inner = inner.child(
                        div()
                            .px(px(4.5))
                            .py(px(1.))
                            .rounded_full()
                            .bg(rgba(with_alpha(theme.accent_cyan, 34)))
                            .text_size(px(9.5))
                            .font_semibold()
                            .text_color(rgba(theme.accent_cyan))
                            .child(proj.active_workers.to_string()),
                    );
                } else if !proj.loaded {
                    inner = inner.child(
                        div()
                            .text_size(px(9.5))
                            .text_color(rgba(theme.text_tertiary))
                            .child(t("staff.pulse.dormant")),
                    );
                }
                pills = pills.child(
                    Button::new(gpui::SharedString::from(btn_id))
                        .debug_selector(move || sel_id.clone())
                        .custom(self.staff_button_style(selected, cx))
                        .small()
                        .h(px(26.))
                        .px(px(9.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(if selected {
                            self.staff_selected_line()
                        } else {
                            self.staff_line()
                        }))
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
        // Unassigned history is a session scope. Keep it in the existing badge
        // so a separate heading cannot displace the top of the transcript.
        let wish = self.staff.ws.chat_wish();
        let done = wish.is_some_and(|w| w.status == norma::protocol::WishStatus::Done);
        let session_text = if let Some(w) = wish {
            t(if done {
                "staff.wishes.section_done"
            } else {
                [
                    "staff.matter.attention",
                    "staff.matter.working",
                    "staff.matter.waiting",
                ][self.staff.ws.matter_group(w)]
            })
            .to_owned()
        } else if self.staff.ws.has_workspace_history() {
            t("staff.matter.workspace_history").to_owned()
        } else if turns == 0 {
            t("staff.pulse.single_session").to_owned()
        } else if turns == 1 {
            t("staff.chat.session_turns_one").to_owned()
        } else {
            tf("staff.chat.session_turns", &[("count", turns.to_string())])
        };
        let entity = cx.weak_entity();
        let controls = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(5.))
            .child(
                div()
                    .h(px(24.))
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .text_color(rgba(if done {
                        theme.success
                    } else {
                        theme.text_secondary
                    }))
                    .child(session_text),
            )
            .child(
                Button::new("staff-session-more")
                    .debug_selector(|| "staff-session-more".into())
                    .custom(self.staff_button_style(false, cx))
                    .xsmall()
                    .w(px(26.))
                    .h(px(26.))
                    .p(px(0.))
                    .rounded(px(7.))
                    .label("⋯")
                    .tooltip(t("staff.chat.soft_reset_tip"))
                    .dropdown_menu(move |menu, _, _| {
                        let e = entity.clone();
                        menu.item(PopupMenuItem::new(t("staff.chat.soft_reset")).on_click(
                            move |_, _, cx| {
                                let _ = e.update(cx, |app, cx| {
                                    app.user_soft_reset_workspace_staff(cx);
                                });
                            },
                        ))
                    }),
            )
            .child(
                Button::new("staff-fullscreen")
                    .icon(if self.staff.fullscreen {
                        IconName::Minimize
                    } else {
                        IconName::Maximize
                    })
                    .with_size(px(31.))
                    .custom(self.staff_link_style(cx))
                    .on_click(
                        cx.listener(|app, _, window, cx| app.toggle_staff_fullscreen(window, cx)),
                    ),
            )
            .child(
                Button::new("staff-toggle-right-pane")
                    .debug_selector(|| "staff-toggle-right-pane".into())
                    .custom(self.staff_button_style(right_active, cx))
                    .xsmall()
                    .w(px(31.))
                    .h(px(31.))
                    .p(px(0.))
                    .rounded(px(7.))
                    .child(
                        div().flex().items_center().justify_center().child(
                            svg()
                                .path(if right_active {
                                    "icons/panel-right-close.svg"
                                } else {
                                    "icons/panel-right-open.svg"
                                })
                                .w(px(15.))
                                .h(px(15.))
                                .text_color(rgba(if right_active {
                                    theme.accent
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

        if let Some(w) = self.staff.ws.chat_wish() {
            let mut title = div().flex_1().min_w_0().flex().flex_col().gap(px(4.));
            if let Some(project) = &w.project_name_snapshot {
                title = title.child(
                    div()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(rgba(theme.text_secondary))
                        .child(project.clone()),
                );
            }
            pills = title.child(
                div()
                    .text_size(px(20.))
                    .font_semibold()
                    .whitespace_normal()
                    .child(w.title.clone()),
            );
        }
        div()
            .id("staff-pulse-bar")
            .debug_selector(|| "staff-pulse-bar".into())
            .flex_none()
            .min_h(px(84.))
            .py(px(12.))
            .when(
                super::sidebar_width(window) == 0. && !self.staff.fullscreen,
                |bar| {
                    bar.pl(px(64.)).child(
                        Button::new("staff-sidebar")
                            .icon(IconName::Menu)
                            .custom(self.staff_link_style(cx))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.sidebar_open = !app.staff.sidebar_open;
                                cx.notify();
                            })),
                    )
                },
            )
            .border_b_1()
            .border_color(rgba(self.staff_line()))
            .bg(rgba(theme.panel))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .id("staff-project-scroll")
                    .flex_1()
                    .min_w_0()
                    .max_h(px(96.))
                    .overflow_y_scroll()
                    .child(pills),
            )
            .child(controls)
    }

    /// 选中单个项目脉冲胶囊时展示项目透镜提示条：强调「仍是同一会话，仅高亮相关消息」。
    pub(super) fn render_staff_lens_banner(&self, cx: &mut Context<Self>) -> Option<Div> {
        let area_id = self.staff.ws.project_pulse_filter.as_deref()?;
        let theme = self.staff_theme();
        let name = self
            .workspace_projects_summary(cx)
            .into_iter()
            .find(|p| p.area_id == area_id)
            .map(|p| p.name)
            .unwrap_or_else(|| area_id.to_owned());
        Some(
            div()
                .flex_none()
                .px(px(16.))
                .py(px(6.))
                .bg(rgba(self.staff_selected_bg()))
                .border_b_1()
                .border_color(rgba(self.staff_selected_line()))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(7.))
                        .child(
                            div()
                                .flex_none()
                                .size(px(6.))
                                .rounded_full()
                                .bg(rgba(theme.accent)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(rgba(theme.accent))
                                .child(tf("staff.pulse.lens_active", &[("name", name)])),
                        ),
                )
                .child(
                    Button::new("staff-lens-clear")
                        .debug_selector(|| "staff-lens-clear".into())
                        .custom(self.staff_link_style(cx))
                        .xsmall()
                        .h(px(22.))
                        .px(px(8.))
                        .rounded_full()
                        .label(t("staff.pulse.lens_clear"))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.staff.ws.project_pulse_filter = None;
                            cx.notify();
                        })),
                ),
        )
    }
}
