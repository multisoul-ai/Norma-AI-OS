//! 知识地图 GPUI 0.3.0 `canvas` 贝塞尔连线、切线箭头、迷雾斜纹与圆角节点卡绘制。

use super::appearance::map_node_palette;
use super::knowledge_map_layout::{compute_dag_layout, relative_rect, LocalRect, FIT_MIN_SCALE};
use super::*;
use gpui::{
    canvas, div, point, prelude::*, px, rgba, Bounds, Div, MouseButton, PathBuilder, Pixels, Point,
    Stateful, Window,
};
use norma::protocol::{
    KnowledgeMap, MapNode, MapNodeCategory, NodeActor, NodeStatus, NodeWorkerState,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use ui::component::StyledExt;
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

#[derive(Clone, Copy)]
struct EdgePaint {
    from: LocalRect,
    to: LocalRect,
    layer_span: usize,
    canvas_w: f32,
    canvas_h: f32,
    scale: f32,
    color: u32,
    width: f32,
}

struct NodeCardStyle {
    rect: LocalRect,
    dist: Option<usize>,
    selected: bool,
    highlighted: bool,
    horizontal: bool,
    scale: f32,
}

impl MultisoulApp {
    /// 渲染知识地图 DAG 画布：底层 `canvas` 自绘贝塞尔曲线与切线箭头，上层为不透明圆角节点卡与迷雾斜纹。
    pub(super) fn render_knowledge_map_graph(
        &self,
        map: &KnowledgeMap,
        horizontal: bool,
        scale: f32,
        selected_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.staff_theme();
        let layout = compute_dag_layout(map, horizontal, scale);
        let mut edges = Vec::new();
        let node_by_id: HashMap<&str, &MapNode> =
            map.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        for node in &map.nodes {
            let Some(&to_rect) = layout.positions.get(&node.id) else {
                continue;
            };
            for dep in &node.blocked_by {
                let Some(&from_rect) = layout.positions.get(dep) else {
                    continue;
                };
                let dep_done = node_by_id
                    .get(dep.as_str())
                    .is_some_and(|d| d.status == NodeStatus::Done);
                let is_fog = node.category == MapNodeCategory::Fog;
                let color = if dep_done && node.status == NodeStatus::Done {
                    with_alpha(theme.success, 180)
                } else if is_fog {
                    with_alpha(theme.accent_violet, 145)
                } else if layout.frontier_set.contains(&node.id) {
                    with_alpha(theme.accent_cyan, 175)
                } else {
                    with_alpha(theme.text_primary, 84)
                };
                let from_layer = layout.layer_index.get(dep).copied().unwrap_or(0);
                let to_layer = layout.layer_index.get(&node.id).copied().unwrap_or(0);
                edges.push(EdgePaint {
                    from: from_rect,
                    to: to_rect,
                    layer_span: to_layer.saturating_sub(from_layer),
                    canvas_w: layout.width,
                    canvas_h: layout.height,
                    scale,
                    color,
                    width: if layout.frontier_set.contains(&node.id) {
                        1.8
                    } else {
                        1.4
                    },
                });
            }
        }

        let painted: Rc<RefCell<Vec<Bounds<Pixels>>>> = Rc::new(RefCell::new(Vec::new()));
        let painted_read = painted.clone();
        let edge_layer = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let origin = bounds.origin;
                let _measured: Vec<LocalRect> = painted_read
                    .borrow()
                    .iter()
                    .map(|b| relative_rect(*b, origin))
                    .collect();
                for edge in &edges {
                    paint_bezier_edge(window, origin, *edge, horizontal);
                }
            },
        )
        .absolute()
        .inset_0();

        let mut nodes_layer =
            div()
                .relative()
                .size_full()
                .on_children_prepainted(move |children, _, _| {
                    *painted.borrow_mut() = children;
                });

        for node in &map.nodes {
            let Some(&rect) = layout.positions.get(&node.id) else {
                continue;
            };
            let style = NodeCardStyle {
                rect,
                dist: layout.dist_to_destination.get(&node.id).copied(),
                selected: selected_id == Some(node.id.as_str()),
                highlighted: self.staff.ws.is_node_highlighted(&map.id, &node.id),
                horizontal,
                scale,
            };
            nodes_layer = nodes_layer.child(self.render_map_node_card(node, style, cx));
        }
        div()
            .relative()
            .flex_none()
            .w(px(layout.width))
            .h(px(layout.height))
            .child(edge_layer)
            .child(nodes_layer)
    }

    fn render_map_node_card(
        &self,
        node: &MapNode,
        style: NodeCardStyle,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let pal = map_node_palette(theme, node.category, node.status, node.worker_state);
        let node_id = node.id.clone();
        let prefix = if style.horizontal { "h" } else { "v" };
        let elem_id = format!("staff-map-node-{prefix}-{}", node.id);
        let sel_id = format!("staff-map-node-{}", node.id);
        let font_scale = style.scale.clamp(FIT_MIN_SCALE, 1.0);
        let is_fog = node.category == MapNodeCategory::Fog && node.status != NodeStatus::Done;
        let fog_stripe_color = with_alpha(theme.accent_violet, 42);
        let border_col = if style.selected {
            theme.accent_cyan
        } else if style.highlighted {
            theme.accent_warm
        } else {
            pal.border
        };

        let hop_text = if node.category == MapNodeCategory::Destination {
            "★".to_owned()
        } else if node.status == NodeStatus::Done {
            "✓".to_owned()
        } else {
            style
                .dist
                .map(|d| {
                    if d == 1 {
                        t("staff.map.hop_count_one").to_owned()
                    } else {
                        tf("staff.map.hop_count", &[("count", d.to_string())])
                    }
                })
                .unwrap_or_default()
        };

        // 外层圆角容器 + 内缩左侧 3.5px 胶囊语义条，避免 GPUI 圆角半径钳位刺穿 10px 外框。
        div()
            .id(gpui::SharedString::from(elem_id))
            .debug_selector(move || sel_id.clone())
            .absolute()
            .left(px(style.rect.x))
            .top(px(style.rect.y))
            .w(px(style.rect.w))
            .h(px(style.rect.h))
            .rounded(px(10.))
            .bg(rgba(pal.fill))
            .border_1()
            .border_color(rgba(border_col))
            .hover(move |s| s.border_color(rgba(theme.accent_cyan)))
            .cursor_pointer()
            .flex()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                app.staff.ws.selected_node_id = Some(node_id.clone());
                cx.notify();
            }))
            .when(is_fog, |card| {
                card.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let local = LocalRect {
                                x: 8.0,
                                y: 6.0,
                                w: (f32::from(bounds.size.width) - 16.0).max(0.0),
                                h: (f32::from(bounds.size.height) - 12.0).max(0.0),
                            };
                            paint_fog_stripes(window, bounds.origin, local, fog_stripe_color);
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .child(
                div()
                    .w(px(3.5))
                    .my(px(7.))
                    .ml(px(3.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgba(pal.bar)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(8. * font_scale))
                    .py(px(4.5 * font_scale))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .px(px(5.))
                                            .rounded(px(4.))
                                            .bg(rgba(pal.badge_bg))
                                            .text_size(px(9.5 * font_scale))
                                            .text_color(rgba(pal.badge_fg))
                                            .child(category_label(node.category)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(9.5 * font_scale))
                                            .text_color(rgba(theme.text_tertiary))
                                            .child(actor_label(node.actor)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(9.5 * font_scale))
                                    .text_color(rgba(pal.badge_fg))
                                    .child(hop_text),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(11.5 * font_scale))
                            .font_medium()
                            .text_color(rgba(if node.status == NodeStatus::Excluded {
                                theme.text_tertiary
                            } else {
                                theme.text_primary
                            }))
                            .when(node.status == NodeStatus::Excluded, |d| d.line_through())
                            .child(node.title.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(9.5 * font_scale))
                            .text_color(rgba(pal.badge_fg))
                            .child(node_status_label(node)),
                    ),
            )
    }
}

fn paint_bezier_edge(
    window: &mut Window,
    origin: Point<Pixels>,
    edge: EdgePaint,
    horizontal: bool,
) {
    let s = edge.scale.clamp(FIT_MIN_SCALE, 1.25);
    let mut stroke = PathBuilder::stroke(px(edge.width));
    let (end, tangent) = if edge.layer_span >= 2 && horizontal {
        // 跨层横边沿上/下外侧安全走廊绕行，避开中间层节点包围盒。
        let top_lane = edge.from.center_y() <= edge.canvas_h * 0.5;
        let lane_y = if top_lane {
            9.0 * s
        } else {
            edge.canvas_h - 9.0 * s
        };
        let sx = edge.from.right();
        let sy = edge.from.center_y();
        let ex = edge.to.x;
        let ey = if top_lane {
            edge.to.y + 18.0 * s
        } else {
            edge.to.bottom() - 18.0 * s
        };
        let turn_x1 = sx + 44.0 * s;
        let turn_x2 = (ex - 44.0 * s).max(turn_x1);
        let p = |x: f32, y: f32| point(origin.x + px(x), origin.y + px(y));
        stroke.move_to(p(sx, sy));
        stroke.cubic_bezier_to(
            p(turn_x1, lane_y),
            p(sx + 24.0 * s, sy),
            p(turn_x1 - 18.0 * s, lane_y),
        );
        if turn_x2 > turn_x1 {
            stroke.line_to(p(turn_x2, lane_y));
        }
        stroke.cubic_bezier_to(
            p(ex, ey),
            p(turn_x2 + 18.0 * s, lane_y),
            p(ex - 24.0 * s, ey),
        );
        (p(ex, ey), (1.0_f32, 0.0_f32))
    } else if edge.layer_span >= 2 {
        // 跨层纵边沿左/右外侧安全走廊绕行，避开中间层全宽卡片。
        let left_lane = edge.from.center_x() <= edge.canvas_w * 0.5;
        let lane_x = if left_lane {
            9.0 * s
        } else {
            edge.canvas_w - 9.0 * s
        };
        let sx = if left_lane {
            edge.from.x + 28.0 * s
        } else {
            edge.from.right() - 28.0 * s
        };
        let sy = edge.from.bottom();
        let ex = if left_lane {
            edge.to.x + 28.0 * s
        } else {
            edge.to.right() - 28.0 * s
        };
        let ey = edge.to.y;
        let turn_y1 = sy + 16.0 * s;
        let turn_y2 = (ey - 16.0 * s).max(turn_y1);
        let p = |x: f32, y: f32| point(origin.x + px(x), origin.y + px(y));
        stroke.move_to(p(sx, sy));
        stroke.cubic_bezier_to(
            p(lane_x, turn_y1),
            p(sx, sy + 10.0 * s),
            p(lane_x, sy + 4.0 * s),
        );
        if turn_y2 > turn_y1 {
            stroke.line_to(p(lane_x, turn_y2));
        }
        stroke.cubic_bezier_to(p(ex, ey), p(lane_x, ey - 4.0 * s), p(ex, ey - 10.0 * s));
        (p(ex, ey), (0.0_f32, 1.0_f32))
    } else if horizontal {
        let sx = edge.from.right();
        let sy = edge.from.center_y();
        let ex = edge.to.x;
        let ey = edge.to.center_y();
        let dx = ((ex - sx).abs() * 0.45).max(20.0);
        let start = point(origin.x + px(sx), origin.y + px(sy));
        let end = point(origin.x + px(ex), origin.y + px(ey));
        stroke.move_to(start);
        stroke.cubic_bezier_to(
            end,
            point(origin.x + px(sx + dx), origin.y + px(sy)),
            point(origin.x + px(ex - dx), origin.y + px(ey)),
        );
        (end, (1.0_f32, 0.0_f32))
    } else {
        let sx = edge.from.center_x();
        let sy = edge.from.bottom();
        let ex = edge.to.center_x();
        let ey = edge.to.y;
        let dy = ((ey - sy).abs() * 0.5).max(16.0);
        let start = point(origin.x + px(sx), origin.y + px(sy));
        let end = point(origin.x + px(ex), origin.y + px(ey));
        stroke.move_to(start);
        stroke.cubic_bezier_to(
            end,
            point(origin.x + px(sx), origin.y + px(sy + dy)),
            point(origin.x + px(ex), origin.y + px(ey - dy)),
        );
        (end, (0.0_f32, 1.0_f32))
    };
    if let Ok(path) = stroke.build() {
        window.paint_path(path, rgba(edge.color));
    }
    let arrow = 6.0_f32;
    let half = 3.5_f32;
    let (tx, ty) = tangent;
    let (nx, ny) = (-ty, tx);
    let base_x = f32::from(end.x) - tx * arrow;
    let base_y = f32::from(end.y) - ty * arrow;
    let mut head = PathBuilder::fill();
    head.add_polygon(
        &[
            end,
            point(px(base_x + nx * half), px(base_y + ny * half)),
            point(px(base_x - nx * half), px(base_y - ny * half)),
        ],
        true,
    );
    if let Ok(path) = head.build() {
        window.paint_path(path, rgba(edge.color));
    }
}

fn paint_fog_stripes(window: &mut Window, origin: Point<Pixels>, rect: LocalRect, color: u32) {
    if rect.w <= 1.0 || rect.h <= 1.0 {
        return;
    }
    let step = 12.0_f32;
    let span = rect.w + rect.h;
    let mut d = step;
    while d < span {
        // 标准 45° 斜线（左下→右上）：(x0, y0) 沿左边→底边移动，(x1, y1) 沿顶边→右边移动。
        let x0 = rect.x + (d - rect.h).max(0.0);
        let y0 = rect.y + d.min(rect.h);
        let x1 = rect.x + d.min(rect.w);
        let y1 = rect.y + (d - rect.w).max(0.0);
        let mut line = PathBuilder::stroke(px(1.0));
        line.move_to(point(origin.x + px(x0), origin.y + px(y0)));
        line.line_to(point(origin.x + px(x1), origin.y + px(y1)));
        if let Ok(path) = line.build() {
            window.paint_path(path, rgba(color));
        }
        d += step;
    }
}

pub(super) fn category_label(cat: MapNodeCategory) -> &'static str {
    t(match cat {
        MapNodeCategory::Research => "staff.map.cat_research",
        MapNodeCategory::Grilling => "staff.map.cat_grilling",
        MapNodeCategory::Prototype => "staff.map.cat_prototype",
        MapNodeCategory::Execution => "staff.map.cat_execution",
        MapNodeCategory::Fog => "staff.map.cat_fog",
        MapNodeCategory::Destination => "staff.map.cat_destination",
    })
}

pub(super) fn actor_label(actor: NodeActor) -> &'static str {
    t(match actor {
        NodeActor::Ai => "staff.map.actor_ai",
        NodeActor::Hitl => "staff.map.actor_hitl",
        NodeActor::Me => "staff.map.actor_me",
    })
}

pub(super) fn node_status_label(node: &MapNode) -> &'static str {
    if node.category == MapNodeCategory::Fog && node.status != NodeStatus::Done {
        return t("staff.map.status_fog");
    }
    if node.status == NodeStatus::Running
        && node.worker_state == Some(NodeWorkerState::FinishedPendingReview)
    {
        return t("staff.map.status_pending_review");
    }
    t(match node.status {
        NodeStatus::Pending => "staff.map.status_pending",
        NodeStatus::Ready => "staff.map.status_ready",
        NodeStatus::Running => "staff.map.status_running",
        NodeStatus::WaitingHitl => "staff.map.status_waiting_hitl",
        NodeStatus::Done => "staff.map.status_done",
        NodeStatus::Failed => "staff.map.status_failed",
        NodeStatus::Excluded => "staff.map.status_excluded",
    })
}
