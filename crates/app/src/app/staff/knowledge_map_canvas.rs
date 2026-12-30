//! 知识地图 GPUI 0.3.0 DAG 组装：边层构造、阶段列头与节点层桥接。

use super::knowledge_map_layout::{compute_dag_layout, relative_rect, LocalRect, FIT_MIN_SCALE};
use super::knowledge_map_nodes::NodeCardStyle;
pub(super) use super::knowledge_map_nodes::{actor_label, category_label, node_status_label};
use super::knowledge_map_paint::{paint_bezier_edge, paint_dot_grid, EdgePaint};
use super::*;
use gpui::{canvas, div, prelude::*, px, rgba, Bounds, Div, Pixels};
use norma::protocol::{KnowledgeMap, MapNode, MapNodeCategory, NodeStatus};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use ui::component::StyledExt;
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    /// 渲染知识地图 DAG 画布：点阵背景 + 贝塞尔连线/箭头 + 高保真圆角节点与终点锚卡。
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
        let metrics = brain::knowledge_map::compute_metrics(map);
        let crit_only = self.staff.ws.critical_path_only;
        let mut edges = Vec::new();
        let node_by_id: HashMap<&str, &MapNode> =
            map.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        for node in &map.nodes {
            let Some(&to_rect) = layout.positions.get(&node.id) else {
                continue;
            };
            let active_deps: Vec<&String> = node
                .blocked_by
                .iter()
                .filter(|d| layout.positions.contains_key(*d))
                .collect();
            let dep_total = active_deps.len();
            let is_dest = node.category == MapNodeCategory::Destination;
            for (slot_idx, dep) in active_deps.iter().enumerate() {
                let Some(&from_rect) = layout.positions.get(*dep) else {
                    continue;
                };
                let dep_done = node_by_id
                    .get(dep.as_str())
                    .is_some_and(|d| d.status == NodeStatus::Done);
                let is_fog =
                    node.category == MapNodeCategory::Fog && node.status != NodeStatus::Done;
                let is_crit =
                    layout.critical_set.contains(*dep) && layout.critical_set.contains(&node.id);
                let dimmed = crit_only && !is_crit;
                let base_color = if crit_only && is_crit {
                    with_alpha(theme.accent, 235)
                } else if dep_done && node.status == NodeStatus::Done {
                    with_alpha(theme.success, 170)
                } else if is_fog {
                    with_alpha(theme.accent_violet, 155)
                } else if layout.frontier_set.contains(&node.id) {
                    with_alpha(theme.accent, 190)
                } else {
                    with_alpha(theme.text_primary, 84)
                };
                let color = if dimmed {
                    with_alpha(theme.text_primary, 32)
                } else {
                    base_color
                };
                let spread = if dep_total <= 1 {
                    0.0
                } else {
                    slot_idx as f32 - (dep_total as f32 - 1.0) * 0.5
                };
                let step = match (horizontal, is_dest) {
                    (false, true) => 42.0 * scale,
                    (false, false) => 22.0 * scale,
                    (true, true) => 20.0 * scale,
                    (true, false) => 14.0 * scale,
                };
                let from_row = layout.visual_row_index.get(*dep).copied().unwrap_or(0);
                let to_row = layout.visual_row_index.get(&node.id).copied().unwrap_or(0);
                edges.push(EdgePaint {
                    from: from_rect,
                    to: to_rect,
                    layer_span: to_row.saturating_sub(from_row),
                    lane_x: 0.,
                    canvas_h: layout.height,
                    scale,
                    color,
                    width: if crit_only && is_crit {
                        2.3
                    } else if layout.frontier_set.contains(&node.id) {
                        1.8
                    } else {
                        1.4
                    },
                    dashed: is_fog,
                    target_slot_offset: spread * step,
                });
            }
        }

        if !horizontal {
            super::knowledge_map_paint::route_vertical_edges(&mut edges, layout.width, scale);
        }
        let painted: Rc<RefCell<Vec<Bounds<Pixels>>>> = Rc::new(RefCell::new(Vec::new()));
        let painted_read = painted.clone();
        let dot_color = with_alpha(theme.text_primary, 20);
        let draw_dots = !horizontal;
        let edge_layer = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let origin = bounds.origin;
                if draw_dots {
                    paint_dot_grid(window, bounds, 10.0, 10.0, dot_color);
                }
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

        if horizontal {
            for (idx, col_x, col_w, is_dest) in &layout.column_x {
                let label = if *is_dest {
                    t("staff.map.stage_dest").to_owned()
                } else {
                    tf("staff.map.stage_col", &[("n", (idx + 1).to_string())])
                };
                nodes_layer = nodes_layer.child(
                    div()
                        .absolute()
                        .left(px(*col_x))
                        .top(px(6. * scale))
                        .w(px(*col_w))
                        .text_center()
                        .text_size(px(10.5 * scale.clamp(FIT_MIN_SCALE, 1.0)))
                        .font_semibold()
                        .text_color(rgba(if *is_dest {
                            theme.accent
                        } else {
                            theme.text_tertiary
                        }))
                        .child(label),
                );
            }
        }

        for node in &map.nodes {
            let Some(&rect) = layout.positions.get(&node.id) else {
                continue;
            };
            let is_crit = layout.critical_set.contains(&node.id);
            let style = NodeCardStyle {
                hosted: map.host_schedule.is_some(),
                rect,
                dist: layout.dist_to_destination.get(&node.id).copied(),
                selected: selected_id == Some(node.id.as_str()),
                highlighted: self.staff.ws.is_node_highlighted(&map.id, &node.id),
                critical: is_crit,
                dimmed: crit_only && !is_crit,
                horizontal,
                scale,
                remaining: metrics.known_remaining(),
                fog_count: metrics.fog_count,
            };
            let card = if node.category == MapNodeCategory::Destination {
                self.render_destination_node_card(node, style, cx)
            } else {
                self.render_map_node_card(node, style, cx)
            };
            nodes_layer = nodes_layer.child(card);
        }

        div()
            .relative()
            .flex_none()
            .w(px(layout.width))
            .h(px(layout.height))
            .child(edge_layer)
            .child(nodes_layer)
    }
}
