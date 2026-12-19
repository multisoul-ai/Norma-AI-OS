//! 知识地图纯几何拓扑布局、缩放钳位与 `on_children_prepainted` 原点换算（无渲染副作用）。

use brain::knowledge_map::compute_metrics;
use gpui::{Bounds, Pixels, Point};
use norma::protocol::{KnowledgeMap, MapNode};
use std::collections::HashMap;

pub(crate) const FIT_MIN_SCALE: f32 = 0.65;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LocalRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl LocalRect {
    pub fn center_x(self) -> f32 {
        self.x + self.w * 0.5
    }
    pub fn center_y(self) -> f32 {
        self.y + self.h * 0.5
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
}

/// 将 `on_children_prepainted` 收集到的窗口绝对边界换算为相对 `canvas` 原点的局部矩形。
pub(crate) fn relative_rect(child: Bounds<Pixels>, canvas_origin: Point<Pixels>) -> LocalRect {
    LocalRect {
        x: f32::from(child.origin.x - canvas_origin.x),
        y: f32::from(child.origin.y - canvas_origin.y),
        w: f32::from(child.size.width),
        h: f32::from(child.size.height),
    }
}

/// 放大横图 Fit-to-View 缩放计算：强制 `>= 0.65` 下限缓解 `MonochromeSprite` 缩放发虚（D26）。
pub(crate) fn clamped_fit_scale(content_w: f32, content_h: f32, view_w: f32, view_h: f32) -> f32 {
    if content_w <= 1.0 || content_h <= 1.0 || view_w <= 1.0 || view_h <= 1.0 {
        return 1.0;
    }
    let sx = (view_w - 48.0).max(64.0) / content_w;
    let sy = (view_h - 48.0).max(64.0) / content_h;
    sx.min(sy).clamp(FIT_MIN_SCALE, 1.0)
}

#[derive(Clone, Debug)]
pub(crate) struct DagLayout {
    pub positions: HashMap<String, LocalRect>,
    pub layer_index: HashMap<String, usize>,
    pub dist_to_destination: HashMap<String, usize>,
    pub frontier_set: std::collections::HashSet<String>,
    pub width: f32,
    pub height: f32,
}

/// 严格按后端 `compute_metrics(map).layers` 拓扑分层定位（绝不信任模型提供的行列坐标）。
pub(crate) fn compute_dag_layout(map: &KnowledgeMap, horizontal: bool, scale: f32) -> DagLayout {
    let metrics = compute_metrics(map);
    let node_by_id: HashMap<&str, &MapNode> =
        map.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let total_layers = metrics.layers.len().max(1);
    let mut layer_index = HashMap::new();
    let mut dist_to_destination = HashMap::new();
    for (idx, layer) in metrics.layers.iter().enumerate() {
        let hops = total_layers.saturating_sub(1).saturating_sub(idx);
        for id in layer {
            layer_index.insert(id.clone(), idx);
            dist_to_destination.insert(id.clone(), hops);
        }
    }
    let frontier_set: std::collections::HashSet<String> =
        metrics.frontier.iter().cloned().collect();
    let s = scale.clamp(FIT_MIN_SCALE, 1.25);
    let mut positions = HashMap::new();

    if horizontal {
        let pad_x = 16.0 * s;
        // 顶部/底部留出安全走廊，供跨层边（span >= 2）绕行而不穿模中间节点。
        let pad_y = 26.0 * s;
        let node_w = 196.0 * s;
        let node_h = 84.0 * s;
        let col_gap = 62.0 * s;
        let row_gap = 20.0 * s;
        let max_rows = metrics.layers.iter().map(Vec::len).max().unwrap_or(1);
        let total_h =
            pad_y * 2.0 + max_rows as f32 * node_h + (max_rows.saturating_sub(1)) as f32 * row_gap;
        let total_w = pad_x * 2.0
            + total_layers as f32 * node_w
            + (total_layers.saturating_sub(1)) as f32 * col_gap;
        for (layer_idx, ids) in metrics.layers.iter().enumerate() {
            let group_h =
                ids.len() as f32 * node_h + (ids.len().saturating_sub(1)) as f32 * row_gap;
            let start_y = ((total_h - group_h) * 0.5).max(pad_y);
            let x = pad_x + layer_idx as f32 * (node_w + col_gap);
            for (idx, id) in ids.iter().enumerate() {
                if node_by_id.contains_key(id.as_str()) {
                    positions.insert(
                        id.clone(),
                        LocalRect {
                            x,
                            y: start_y + idx as f32 * (node_h + row_gap),
                            w: node_w,
                            h: node_h,
                        },
                    );
                }
            }
        }
        return DagLayout {
            positions,
            layer_index,
            dist_to_destination,
            frontier_set,
            width: total_w,
            height: total_h,
        };
    }

    // 纵图左右留出外侧走廊避开跨层边穿模，同时收紧行高确保 5 层展开后底部终点 ★ 完整可见。
    let pad_x = 22.0 * s;
    let pad_y = 10.0 * s;
    let node_w = 158.0 * s;
    let single_w = 278.0 * s;
    let node_h = 62.0 * s;
    let col_gap = 12.0 * s;
    let row_gap = 20.0 * s;
    let max_cols = metrics
        .layers
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(1)
        .min(2);
    let inner_w = if max_cols <= 1 {
        single_w
    } else {
        (max_cols as f32 * node_w + (max_cols - 1) as f32 * col_gap).max(single_w)
    };
    let total_w = inner_w + pad_x * 2.0;
    let mut y = pad_y;
    for ids in &metrics.layers {
        if ids.len() == 1 {
            let w = single_w.min(inner_w);
            positions.insert(
                ids[0].clone(),
                LocalRect {
                    x: (total_w - w) * 0.5,
                    y,
                    w,
                    h: node_h,
                },
            );
            y += node_h + row_gap;
        } else {
            for chunk in ids.chunks(2) {
                let row_w =
                    chunk.len() as f32 * node_w + (chunk.len().saturating_sub(1)) as f32 * col_gap;
                let start_x = ((total_w - row_w) * 0.5).max(pad_x);
                for (i, id) in chunk.iter().enumerate() {
                    positions.insert(
                        id.clone(),
                        LocalRect {
                            x: start_x + i as f32 * (node_w + col_gap),
                            y,
                            w: node_w,
                            h: node_h,
                        },
                    );
                }
                y += node_h + row_gap;
            }
        }
    }
    DagLayout {
        positions,
        layer_index,
        dist_to_destination,
        frontier_set,
        width: total_w,
        height: (y - row_gap + pad_y).max(160.0),
    }
}
