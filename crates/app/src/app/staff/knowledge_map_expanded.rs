//! 知识地图全屏放大横向拓扑覆盖层（默认 1:1 拖拽平移、Fit-to-View `>=0.65` 下限与侧滑决策抽屉）。

use super::knowledge_map_canvas::{actor_label, category_label, node_status_label};
use super::knowledge_map_layout::{clamped_fit_scale, compute_dag_layout};
use super::*;
use brain::knowledge_map::compute_metrics;
use gpui::{div, prelude::*, px, rgba, Div, MouseButton, Stateful, Window};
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
        let map = self.staff.ws.focused_map()?.clone();
        let theme = self.staff_theme();
        let metrics = compute_metrics(&map);
        let selected_node = self.staff.ws.selected_node(&map).cloned();
        let selected_id = selected_node.as_ref().map(|n| n.id.as_str());
        let vp = window.viewport_size();
        let drawer_w = if self.staff.ws.expanded_decisions_open {
            340.0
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
        let rem = metrics.remaining_count;

        let top_bar = div()
            .flex_none()
            .h(px(48.))
            .px(px(16.))
            .border_b_1()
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
                    .child(div().text_size(px(15.)).font_semibold().child(
                        if !map.destination_summary.trim().is_empty() {
                            map.destination_summary.clone()
                        } else {
                            map.id.clone()
                        },
                    ))
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(rgba(with_alpha(theme.accent_cyan, 30)))
                            .text_size(px(11.))
                            .text_color(rgba(theme.accent_cyan))
                            .child(if rem == 0 {
                                t("staff.map.reached_dest").to_owned()
                            } else {
                                tf("staff.map.remaining_to_dest", &[("count", rem.to_string())])
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgba(theme.text_tertiary))
                            .child(t("staff.map.drag_hint")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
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
                            .label(t("staff.map.decisions_drawer"))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.ws.expanded_decisions_open =
                                    !app.staff.ws.expanded_decisions_open;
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
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(rgba(theme.graphite))
            .cursor_grab()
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

        let bottom = selected_node.map(|node| {
            div()
                .flex_none()
                .min_h(px(88.))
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
                                    node_status_label(&node)
                                )),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(rgba(theme.text_secondary))
                        .child(
                            node.resolution_summary
                                .clone()
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| node.question_or_goal.clone()),
                        ),
                )
                .child(self.render_map_node_actions(&map, &node, cx))
        });

        Some(
            div()
                .id("staff-map-expanded-overlay")
                .debug_selector(|| "staff-map-expanded-overlay".into())
                .absolute()
                .inset_0()
                .bg(rgba(theme.graphite))
                .occlude()
                .flex()
                .flex_col()
                .child(top_bar)
                .child(div().flex_1().min_h_0().flex().child(stage).when(
                    self.staff.ws.expanded_decisions_open,
                    |body| {
                        body.child(
                            div()
                                .w(px(340.))
                                .flex_none()
                                .h_full()
                                .border_l_1()
                                .border_color(rgba(self.staff_line()))
                                .bg(rgba(theme.panel))
                                .flex()
                                .flex_col()
                                .child(self.render_decisions_tab(window, cx)),
                        )
                    },
                ))
                .children(bottom),
        )
    }
}
