//! 知识地图全屏放大横向拓扑覆盖层（点阵背景随平移同步、阶段列头、直达路径开关、适应窗口与侧滑决策抽屉）。

use super::knowledge_map_canvas::{actor_label, category_label, node_status_label};
use super::knowledge_map_layout::{clamped_fit_scale, compute_dag_layout};
use super::knowledge_map_paint::paint_dot_grid;
use super::*;
use brain::knowledge_map::compute_metrics;
use gpui::{canvas, div, prelude::*, px, rgba, Div, MouseButton, Stateful, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    IconName, Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_knowledge_map_expanded(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.staff.ws.map_expanded {
            return None;
        }
        let map = self.display_worker_map()?;
        let theme = self.staff_theme();
        let metrics = compute_metrics(&map);
        let selected_node = self.staff.ws.selected_node(&map).cloned();
        let selected_id = selected_node.as_ref().map(|n| n.id.as_str());
        let vp = window.viewport_size();
        let drawer_w = if self.staff.ws.expanded_decisions_open {
            348.0
        } else {
            0.0
        };
        let stage_w = (f32::from(vp.width) - 48.0 - drawer_w).max(320.0);
        let stage_h = (f32::from(vp.height) - 210.0).max(240.0);
        let base_layout = compute_dag_layout(&map, true, 1.0);
        let scale = if self.staff.ws.map_fit_to_view {
            clamped_fit_scale(base_layout.width, base_layout.height, stage_w, stage_h)
        } else {
            1.0
        };
        let scaled_w = base_layout.width * scale;
        let scaled_h = base_layout.height * scale;
        let origin_x = ((stage_w - scaled_w) * 0.5).max(24.0);
        let origin_y = ((stage_h - scaled_h) * 0.5).max(24.0);
        let (pan_x, pan_y) = self.staff.ws.map_pan;
        let rem = metrics.known_remaining();
        let fog = metrics.fog_count;
        let crit_only = self.staff.ws.critical_path_only;
        let dec_count = self.staff.ws.decisions.len();
        let dot_color = with_alpha(theme.text_primary, 22);

        let top_bar = div()
            .flex_none()
            .h(px(50.))
            .pr(px(16.))
            .pl(px(
                if cfg!(target_os = "macos") && !window.is_fullscreen() {
                    crate::app::chrome::BRAND_TOGGLE_LEFT
                } else {
                    16.
                },
            ))
            .border_b_1()
            .border_color(rgba(self.staff_line()))
            .bg(rgba(theme.panel))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(
                        div()
                            .flex_none()
                            .size(px(8.))
                            .rounded_full()
                            .bg(rgba(theme.accent)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_shrink_1()
                            .truncate()
                            .text_size(px(15.))
                            .font_semibold()
                            .child(if !map.destination_summary.trim().is_empty() {
                                map.destination_summary.clone()
                            } else {
                                map.id.clone()
                            }),
                    )
                    .when(f32::from(vp.width) >= 1180., |row| {
                        row.child(
                            div()
                                .flex_none()
                                .px(px(6.))
                                .py(px(1.5))
                                .rounded(px(5.))
                                .bg(rgba(self.staff_field()))
                                .text_size(px(10.5))
                                .text_color(rgba(theme.text_secondary))
                                .child(tf(
                                    "staff.map.rev_badge",
                                    &[("rev", map.revision.to_string())],
                                )),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(rgba(self.staff_selected_bg()))
                                .text_size(px(11.))
                                .font_medium()
                                .text_color(rgba(theme.accent))
                                .child(if metrics.reached {
                                    t("staff.map.reached_dest").to_owned()
                                } else {
                                    tf("staff.map.remaining_to_dest", &[("count", rem.to_string())])
                                }),
                        )
                        .when(fog > 0, |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .px(px(7.))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(rgba(with_alpha(theme.accent_violet, 30)))
                                    .border_1()
                                    .border_dashed()
                                    .border_color(rgba(with_alpha(theme.accent_violet, 130)))
                                    .text_size(px(10.5))
                                    .font_semibold()
                                    .text_color(rgba(theme.accent_violet))
                                    .child(tf(
                                        "staff.map.fog_count",
                                        &[("count", fog.to_string())],
                                    )),
                            )
                        })
                        .child(
                            div()
                                .flex_none()
                                .px(px(7.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(rgba(self.staff_field()))
                                .text_size(px(10.5))
                                .font_medium()
                                .text_color(rgba(theme.text_secondary))
                                .child(if metrics.critical_hops == 1 {
                                    t("staff.map.critical_hops_one").to_owned()
                                } else {
                                    tf(
                                        "staff.map.critical_hops",
                                        &[("count", metrics.critical_hops.to_string())],
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(rgba(theme.text_tertiary))
                                .child(t("staff.map.drag_hint")),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        Button::new("staff-map-expanded-critical")
                            .custom(self.staff_button_style(crit_only, cx))
                            .small()
                            .h(px(28.))
                            .px(px(10.))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(if crit_only {
                                self.staff_selected_line()
                            } else {
                                self.staff_line()
                            }))
                            .label(t("staff.map.critical_toggle"))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.ws.critical_path_only = !app.staff.ws.critical_path_only;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("staff-map-fit-toggle")
                            .debug_selector(|| "staff-map-fit-toggle".into())
                            .custom(self.staff_button_style(self.staff.ws.map_fit_to_view, cx))
                            .small()
                            .h(px(28.))
                            .px(px(10.))
                            .rounded_full()
                            .label(if self.staff.ws.map_fit_to_view {
                                t("staff.map.zoom_1x")
                            } else {
                                t("staff.map.fit_to_view")
                            })
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.ws.map_fit_to_view = !app.staff.ws.map_fit_to_view;
                                app.staff.ws.map_pan = (0.0, 0.0);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("staff-map-decisions-drawer")
                            .debug_selector(|| "staff-map-decisions-drawer".into())
                            .custom(
                                self.staff_button_style(self.staff.ws.expanded_decisions_open, cx),
                            )
                            .small()
                            .h(px(28.))
                            .px(px(10.))
                            .rounded_full()
                            .label(format!("{} ({dec_count})", t("staff.map.decisions_drawer")))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.ws.expanded_decisions_open =
                                    !app.staff.ws.expanded_decisions_open;
                                app.staff.ws.map_pan = (0.0, 0.0);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("staff-map-close-expanded")
                            .debug_selector(|| "staff-map-close-expanded".into())
                            .custom(self.staff_neutral_style(cx))
                            .small()
                            .h(px(28.))
                            .px(px(10.))
                            .rounded_full()
                            .icon(IconName::Close)
                            .label(t("staff.map.close_expanded"))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.ws.map_expanded = false;
                                app.staff.ws.map_drag_anchor = None;
                                cx.notify();
                            })),
                    ),
            );

        let stage = div()
            .id("staff-map-expanded-stage")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(rgba(self.staff_panel_subtle()))
            .cursor_grab()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        paint_dot_grid(window, bounds, pan_x + 10.0, pan_y + 10.0, dot_color);
                    },
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, ev: &gpui::MouseDownEvent, _, _| {
                    app.staff.ws.map_drag_anchor = Some((
                        f32::from(ev.position.x) - app.staff.ws.map_pan.0,
                        f32::from(ev.position.y) - app.staff.ws.map_pan.1,
                    ));
                }),
            )
            .on_mouse_move(cx.listener(|app, ev: &gpui::MouseMoveEvent, _, cx| {
                if ev.pressed_button != Some(MouseButton::Left) {
                    app.staff.ws.map_drag_anchor = None;
                    return;
                }
                if let Some((ax, ay)) = app.staff.ws.map_drag_anchor {
                    app.staff.ws.map_pan =
                        (f32::from(ev.position.x) - ax, f32::from(ev.position.y) - ay);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, _, _, _| {
                    app.staff.ws.map_drag_anchor = None;
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, _, _| {
                    app.staff.ws.map_drag_anchor = None;
                }),
            )
            .on_scroll(cx.listener(|app, ev: &gpui::ScrollEvent, _, cx| {
                let delta = ev.delta.pixel_delta(px(20.));
                app.staff.ws.map_pan.0 += f32::from(delta.x);
                app.staff.ws.map_pan.1 += f32::from(delta.y);
                cx.notify();
            }))
            .child(
                div()
                    .relative()
                    .left(px(origin_x + pan_x))
                    .top(px(origin_y + pan_y))
                    .child(self.render_knowledge_map_graph(&map, true, scale, selected_id, cx)),
            );

        let stage = stage.when(f32::from(vp.width) < 1180., |stage| {
            stage.child(
                div()
                    .absolute()
                    .top(px(8.))
                    .left(px(16.))
                    .text_size(px(11.))
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.map.drag_hint")),
            )
        });
        let bottom = if let Some(node) = selected_node {
            div()
                .flex_none()
                .min_h(px(86.))
                .px(px(16.))
                .py(px(12.))
                .border_t_1()
                .border_color(rgba(self.staff_line()))
                .bg(rgba(theme.panel))
                .flex()
                .items_center()
                .gap(px(16.))
                .child(
                    div()
                        .w(px(260.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_semibold()
                                .truncate()
                                .child(node.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgba(theme.text_secondary))
                                .child(format!(
                                    "{} · {} · {}",
                                    category_label(node.category),
                                    actor_label(node.actor),
                                    node_status_label(&node, map.host_schedule.is_some())
                                )),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(rgba(theme.text_secondary))
                        .child(node.question_or_goal.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.render_map_node_actions(&map, &node, cx))
                        .child(
                            Button::new("staff-expanded-deselect")
                                .custom(self.staff_button_style(false, cx))
                                .xsmall()
                                .w(px(26.))
                                .h(px(26.))
                                .p(px(0.))
                                .rounded(px(6.))
                                .icon(IconName::Close)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.staff.ws.selected_node_id = None;
                                    cx.notify();
                                })),
                        ),
                )
        } else {
            div()
                .flex_none()
                .h(px(58.))
                .px(px(16.))
                .border_t_1()
                .border_color(rgba(self.staff_line()))
                .bg(rgba(theme.panel))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(rgba(self.staff_selected_bg()))
                                .text_size(px(11.))
                                .font_semibold()
                                .text_color(rgba(theme.accent))
                                .child(t("staff.map.stage_dest")),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(rgba(theme.text_secondary))
                                .child(map.destination_summary.clone()),
                        ),
                )
                .child(
                    Button::new("staff-expanded-open-dec")
                        .custom(self.staff_link_style(cx))
                        .xsmall()
                        .label(format!(
                            "{} ({dec_count}) ›",
                            t("staff.map.decisions_drawer")
                        ))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.staff.ws.expanded_decisions_open =
                                !app.staff.ws.expanded_decisions_open;
                            cx.notify();
                        })),
                )
        };

        let mut body = div().flex_1().min_h_0().flex().child(stage);
        if self.staff.ws.expanded_decisions_open {
            body = body.child(
                div()
                    .w(px(348.))
                    .flex_none()
                    .h_full()
                    .border_l_1()
                    .border_color(rgba(self.staff_line()))
                    .bg(rgba(self.staff_panel_subtle()))
                    .flex()
                    .flex_col()
                    .child(self.render_decisions_tab(false, cx)),
            );
        }

        Some(
            div()
                .id("staff-map-expanded-overlay")
                .debug_selector(|| "staff-map-expanded-overlay".into())
                .absolute()
                .inset_0()
                .bg(rgba(self.staff_panel_subtle()))
                .occlude()
                .flex()
                .flex_col()
                .child(top_bar)
                .child(body)
                .child(bottom),
        )
    }
}
