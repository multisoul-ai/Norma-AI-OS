//! 知识地图纯几何拓扑布局、关键路径追踪、缩放钳位与 `on_children_prepainted` 原点换算。

use brain::knowledge_map::compute_metrics;
use gpui::{Bounds, Pixels, Point};
use norma::protocol::{KnowledgeMap, MapNode, MapNodeCategory, NodeStatus};
use std::collections::{HashMap, HashSet};

const SIDE: f32 = 24.;
const CARD: f32 = 170.;
const GAP: f32 = 12.;
pub(super) const VERTICAL_WIDTH: f32 = 2. * (SIDE + CARD) + GAP;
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
    pub visual_row_index: HashMap<String, usize>,
    pub column_x: Vec<(usize, f32, f32, bool)>,
    pub dist_to_destination: HashMap<String, usize>,
    pub frontier_set: HashSet<String>,
    pub critical_set: HashSet<String>,
    pub width: f32,
    pub height: f32,
}

/// 严格按后端 `compute_metrics(map).layers` 拓扑分层定位（自动跳过 `Excluded` 节点，计算真实关键路径）。
pub(crate) fn compute_dag_layout(map: &KnowledgeMap, horizontal: bool, scale: f32) -> DagLayout {
    let metrics = compute_metrics(map);
    let node_by_id: HashMap<&str, &MapNode> =
        map.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let active_layers: Vec<Vec<String>> = metrics
        .layers
        .iter()
        .map(|layer| {
            layer
                .iter()
                .filter(|id| {
                    node_by_id
                        .get(id.as_str())
                        .is_some_and(|n| n.status != NodeStatus::Excluded)
                })
                .cloned()
                .collect::<Vec<_>>()
        })
        .filter(|layer| !layer.is_empty())
        .collect();

    let total_layers = active_layers.len().max(1);
    let mut layer_index = HashMap::new();
    for (idx, layer) in active_layers.iter().enumerate() {
        for id in layer {
            layer_index.insert(id.clone(), idx);
        }
    }
    let dist_to_destination =
        compute_distances_to_dest(map, &node_by_id, &layer_index, total_layers);
    let critical_set = compute_critical_nodes(map, &node_by_id, &dist_to_destination);
    let frontier_set: HashSet<String> = metrics.frontier.iter().cloned().collect();
    let s = scale.clamp(FIT_MIN_SCALE, 1.25);
    let mut positions = HashMap::new();
    let mut column_x = Vec::new();

    if horizontal {
        let pad_x = 24.0 * s;
        // 顶部留出阶段标题 + 上方跨层安全走廊，底部留出下方跨层安全走廊。
        let top_header = 28.0 * s;
        let pad_y = 28.0 * s;
        let node_w = 208.0 * s;
        let dest_w = 276.0 * s;
        let node_h = 88.0 * s;
        let col_gap = 54.0 * s;
        let row_gap = 20.0 * s;
        let max_rows = active_layers.iter().map(Vec::len).max().unwrap_or(1);
        let body_h =
            pad_y * 2.0 + max_rows as f32 * node_h + (max_rows.saturating_sub(1)) as f32 * row_gap;
        let total_h = top_header + body_h;
        let mut cursor_x = pad_x;
        for (layer_idx, ids) in active_layers.iter().enumerate() {
            let group_h =
                ids.len() as f32 * node_h + (ids.len().saturating_sub(1)) as f32 * row_gap;
            let start_y = top_header + ((body_h - group_h) * 0.5).max(pad_y);
            let is_dest_col = ids.iter().any(|id| {
                node_by_id
                    .get(id.as_str())
                    .is_some_and(|n| n.category == MapNodeCategory::Destination)
            });
            let col_w = if is_dest_col { dest_w } else { node_w };
            let x = cursor_x;
            column_x.push((layer_idx, x, col_w, is_dest_col));
            for (idx, id) in ids.iter().enumerate() {
                if node_by_id.contains_key(id.as_str()) {
                    positions.insert(
                        id.clone(),
                        LocalRect {
                            x,
                            y: start_y + idx as f32 * (node_h + row_gap),
                            w: col_w,
                            h: node_h,
                        },
                    );
                }
            }
            cursor_x += col_w + col_gap;
        }
        let total_w = (cursor_x - col_gap + pad_x).max(pad_x * 2.0 + node_w);
        return DagLayout {
            positions,
            visual_row_index: layer_index,
            column_x,
            dist_to_destination,
            frontier_set,
            critical_set,
            width: total_w,
            height: total_h,
        };
    }

    // 纵图左右留出外侧走廊避开跨层与同层换行边穿模；卡片高度支持 2 行中文标题与底部信息行。
    let pad_x = SIDE * s;
    let pad_y = 12.0 * s;
    let node_w = CARD * s;
    let single_w = 306.0 * s;
    let node_h = 76.0 * s;
    let dest_h = 66.0 * s;
    let col_gap = GAP * s;
    let row_gap = 24.0 * s;
    let max_cols = active_layers.iter().map(Vec::len).max().unwrap_or(1).min(2);
    let inner_w = if max_cols <= 1 {
        single_w
    } else {
        (max_cols as f32 * node_w + (max_cols - 1) as f32 * col_gap).max(single_w)
    };
    let total_w = inner_w + pad_x * 2.0;
    let mut visual_row_index = HashMap::new();
    let mut vrow = 0usize;
    let mut y = pad_y;
    for ids in &active_layers {
        if ids.len() == 1 {
            let is_dest = node_by_id
                .get(ids[0].as_str())
                .is_some_and(|n| n.category == MapNodeCategory::Destination);
            let h = if is_dest { dest_h } else { node_h };
            let w = single_w.min(inner_w);
            positions.insert(
                ids[0].clone(),
                LocalRect {
                    x: (total_w - w) * 0.5,
                    y,
                    w,
                    h,
                },
            );
            visual_row_index.insert(ids[0].clone(), vrow);
            vrow += 1;
            y += h + row_gap;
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
                    visual_row_index.insert(id.clone(), vrow);
                }
                vrow += 1;
                y += node_h + row_gap;
            }
        }
    }
    DagLayout {
        positions,
        visual_row_index,
        column_x,
        dist_to_destination,
        frontier_set,
        critical_set,
        width: total_w,
        height: (y - row_gap + pad_y).max(160.0),
    }
}

/// 计算每个节点沿最长未完成路径到达终点的关键跳数（与 Hero `critical_hops` 严格一致）。
fn compute_distances_to_dest(
    map: &KnowledgeMap,
    by_id: &HashMap<&str, &MapNode>,
    layer_index: &HashMap<String, usize>,
    total_layers: usize,
) -> HashMap<String, usize> {
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for node in &map.nodes {
        if node.status == NodeStatus::Excluded {
            continue;
        }
        for dep in &node.blocked_by {
            children
                .entry(dep.as_str())
                .or_default()
                .push(node.id.as_str());
        }
    }
    fn longest_to_dest<'a>(
        id: &'a str,
        by_id: &HashMap<&'a str, &'a MapNode>,
        children: &HashMap<&'a str, Vec<&'a str>>,
        memo: &mut HashMap<String, usize>,
    ) -> usize {
        if let Some(&v) = memo.get(id) {
            return v;
        }
        let Some(node) = by_id.get(id) else {
            return 0;
        };
        if node.category == MapNodeCategory::Destination {
            memo.insert(id.to_owned(), 0);
            return 0;
        }
        let weight = usize::from(!matches!(
            node.status,
            NodeStatus::Done | NodeStatus::Excluded
        ));
        let best_child = children
            .get(id)
            .into_iter()
            .flatten()
            .map(|c| longest_to_dest(c, by_id, children, memo))
            .max()
            .unwrap_or(0);
        let total = weight + best_child;
        memo.insert(id.to_owned(), total);
        total
    }
    let mut dist = HashMap::new();
    for node in &map.nodes {
        if node.status != NodeStatus::Excluded {
            let _ = longest_to_dest(node.id.as_str(), by_id, &children, &mut dist);
        }
    }
    for (id, &idx) in layer_index {
        dist.entry(id.clone())
            .or_insert_with(|| total_layers.saturating_sub(1).saturating_sub(idx));
    }
    dist
}

/// 计算从最深未完成节点直达终点的关键路径节点集合（用于「直达路径」高亮模式）。
fn compute_critical_nodes(
    map: &KnowledgeMap,
    by_id: &HashMap<&str, &MapNode>,
    dist: &HashMap<String, usize>,
) -> HashSet<String> {
    let mut set = HashSet::new();
    set.insert(map.destination_id.clone());
    let mut memo: HashMap<String, (usize, Option<String>)> = HashMap::new();
    fn longest_open(
        id: &str,
        by_id: &HashMap<&str, &MapNode>,
        memo: &mut HashMap<String, (usize, Option<String>)>,
    ) -> usize {
        if let Some((v, _)) = memo.get(id) {
            return *v;
        }
        let Some(node) = by_id.get(id) else {
            return 0;
        };
        if matches!(node.status, NodeStatus::Done | NodeStatus::Excluded) {
            memo.insert(id.to_owned(), (0, None));
            return 0;
        }
        let mut best = 0usize;
        let mut best_dep = None;
        for dep in &node.blocked_by {
            let sub = longest_open(dep, by_id, memo);
            if sub > best {
                best = sub;
                best_dep = Some(dep.clone());
            }
        }
        let weight = usize::from(node.category != MapNodeCategory::Destination);
        let total = best + weight;
        memo.insert(id.to_owned(), (total, best_dep));
        total
    }
    let _ = longest_open(&map.destination_id, by_id, &mut memo);
    let mut cursor = Some(map.destination_id.clone());
    while let Some(id) = cursor {
        set.insert(id.clone());
        cursor = memo.get(&id).and_then(|(_, next)| next.clone());
    }
    if set.len() == 1 {
        if let Some((deepest, _)) = dist.iter().max_by_key(|(_, d)| **d) {
            set.insert(deepest.clone());
        }
    }
    set
}
