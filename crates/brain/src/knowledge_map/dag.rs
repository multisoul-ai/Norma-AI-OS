//! 知识地图 DAG 校验、环检测、自动拓扑分层与进度统计。

use super::MapError;
use norma::protocol::{KnowledgeMap, MapNode, MapNodeCategory, NodeStatus, NodeWorkerState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct MapMetrics {
    pub total_non_dest: usize,
    pub done_count: usize,
    pub remaining_count: usize,
    pub fog_count: usize,
    pub running_count: usize,
    pub review_count: usize,
    pub waiting_hitl_count: usize,
    pub failed_count: usize,
    pub excluded_count: usize,
    pub critical_hops: usize,
    pub frontier: Vec<String>,
    pub layers: Vec<Vec<String>>,
    pub reached: bool,
}

impl MapMetrics {
    /// 已知待推进项数（扣除尚未展开的战争迷雾，与 `+ N 迷雾` 胶囊并列显示避免重复计数）。
    pub fn known_remaining(&self) -> usize {
        self.remaining_count.saturating_sub(self.fog_count)
    }

    /// 排除 `Excluded` 后的有效总节点数（用于雷达与目标总进度分母）。
    pub fn active_total(&self) -> usize {
        self.total_non_dest.saturating_sub(self.excluded_count)
    }
}

/// 校验知识地图结构不变量：唯一非空节点 ID、唯一终点、依赖存在、无环。
pub fn validate_dag(nodes: &[MapNode], destination_id: &str) -> Result<(), MapError> {
    let mut by_id = BTreeMap::new();
    let mut dest_count = 0usize;
    for node in nodes {
        let id = node.id.trim();
        if id.is_empty() {
            return Err(MapError::new(
                "map.empty_node_id",
                "node id must not be blank",
                "Give every node a short non-blank id such as `n_research`",
            ));
        }
        if by_id.insert(id, node).is_some() {
            return Err(MapError::new(
                "map.duplicate_node_id",
                format!("duplicate node id `{id}`"),
                "Ensure every node id in the map is unique",
            ));
        }
        if node.category == MapNodeCategory::Destination {
            dest_count += 1;
        }
    }
    if dest_count != 1 {
        return Err(MapError::new(
            "map.missing_destination",
            format!("expected exactly 1 destination node, found {dest_count}"),
            "Include exactly one node with category `destination`",
        ));
    }
    let Some(dest) = by_id.get(destination_id) else {
        return Err(MapError::new(
            "map.missing_destination",
            format!("destination_id `{destination_id}` not found"),
            "Ensure destination_id matches the unique destination node",
        ));
    };
    if dest.category != MapNodeCategory::Destination {
        return Err(MapError::new(
            "map.missing_destination",
            format!("node `{destination_id}` is not category destination"),
            "Set category `destination` on the destination node",
        ));
    }
    for node in nodes {
        for dep in &node.blocked_by {
            if dep == &node.id {
                return Err(MapError::new(
                    "map.cycle_detected",
                    format!("node `{}` depends on itself", node.id),
                    "Remove self-dependency from blocked_by",
                ));
            }
            if !by_id.contains_key(dep.as_str()) {
                return Err(MapError::new(
                    "map.dangling_dep",
                    format!("node `{}` depends on missing node `{dep}`", node.id),
                    "Reference only existing node ids in blocked_by",
                ));
            }
        }
    }
    detect_cycle(&by_id)
}

fn detect_cycle(by_id: &BTreeMap<&str, &MapNode>) -> Result<(), MapError> {
    #[derive(Clone, Copy, Eq, PartialEq)]
    enum Mark {
        Visiting,
        Visited,
    }
    fn dfs<'a>(
        id: &'a str,
        by_id: &BTreeMap<&'a str, &'a MapNode>,
        marks: &mut BTreeMap<&'a str, Mark>,
    ) -> Result<(), MapError> {
        marks.insert(id, Mark::Visiting);
        if let Some(node) = by_id.get(id) {
            for dep in &node.blocked_by {
                match marks.get(dep.as_str()) {
                    Some(Mark::Visiting) => {
                        return Err(MapError::new(
                            "map.cycle_detected",
                            format!("dependency cycle involving `{id}` -> `{dep}`"),
                            "Break the circular dependency in blocked_by so the map stays a DAG",
                        ));
                    }
                    Some(Mark::Visited) => {}
                    None => dfs(dep.as_str(), by_id, marks)?,
                }
            }
        }
        marks.insert(id, Mark::Visited);
        Ok(())
    }
    let mut marks = BTreeMap::new();
    for &id in by_id.keys() {
        if !marks.contains_key(id) {
            dfs(id, by_id, &mut marks)?;
        }
    }
    Ok(())
}

/// 根据上游完成/排除状态自动刷新普通节点的 `Pending` ↔ `Ready`（不覆盖运行中/等待/失败/完成/排除）。
pub fn recompute_readiness(map: &mut KnowledgeMap) {
    if map.host_schedule.is_some() {
        return super::hosted::recompute(map);
    }
    let resolved: BTreeSet<String> = map
        .nodes
        .iter()
        .filter(|node| matches!(node.status, NodeStatus::Done | NodeStatus::Excluded))
        .map(|node| node.id.clone())
        .collect();
    for node in &mut map.nodes {
        if matches!(
            node.status,
            NodeStatus::Running
                | NodeStatus::WaitingHitl
                | NodeStatus::Done
                | NodeStatus::Failed
                | NodeStatus::Excluded
        ) {
            continue;
        }
        if node.category == MapNodeCategory::Fog {
            node.status = NodeStatus::Pending;
            continue;
        }
        let unblocked = node
            .blocked_by
            .iter()
            .all(|dep| resolved.contains(dep.as_str()));
        node.status = if unblocked {
            NodeStatus::Ready
        } else {
            NodeStatus::Pending
        };
    }
}

/// 计算「距终点还剩 N 项」、前沿节点、关键路径步数及自动拓扑分层（绝不信任 LLM `row`/`col`）。
pub fn compute_metrics(map: &KnowledgeMap) -> MapMetrics {
    let mut metrics = MapMetrics::default();
    let by_id: BTreeMap<&str, &MapNode> = map.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    for node in &map.nodes {
        if node.category == MapNodeCategory::Destination {
            continue;
        }
        metrics.total_non_dest += 1;
        match node.status {
            NodeStatus::Done => metrics.done_count += 1,
            NodeStatus::Excluded => metrics.excluded_count += 1,
            NodeStatus::Running => {
                metrics.running_count += 1;
                if node.worker_state == Some(NodeWorkerState::FinishedPendingReview) {
                    metrics.review_count += 1;
                }
            }
            NodeStatus::WaitingHitl => {
                metrics.waiting_hitl_count += 1;
                metrics.frontier.push(node.id.clone());
            }
            NodeStatus::Failed => {
                metrics.failed_count += 1;
                metrics.frontier.push(node.id.clone());
            }
            NodeStatus::Ready => metrics.frontier.push(node.id.clone()),
            NodeStatus::Pending => {}
        }
        if node.category == MapNodeCategory::Fog
            && !matches!(node.status, NodeStatus::Done | NodeStatus::Excluded)
        {
            metrics.fog_count += 1;
        }
    }
    metrics.remaining_count = metrics
        .total_non_dest
        .saturating_sub(metrics.done_count + metrics.excluded_count);
    metrics.reached = metrics.remaining_count == 0 && metrics.fog_count == 0;
    metrics.layers = compute_layers(map, &by_id);
    metrics.critical_hops = compute_critical_hops(map, &by_id);
    metrics
}

fn compute_layers(map: &KnowledgeMap, by_id: &BTreeMap<&str, &MapNode>) -> Vec<Vec<String>> {
    fn depth_of<'a>(
        id: &'a str,
        by_id: &BTreeMap<&'a str, &'a MapNode>,
        memo: &mut BTreeMap<&'a str, usize>,
    ) -> usize {
        if let Some(&depth) = memo.get(id) {
            return depth;
        }
        let depth = by_id
            .get(id)
            .map(|node| {
                node.blocked_by
                    .iter()
                    .filter(|dep| by_id.contains_key(dep.as_str()))
                    .map(|dep| depth_of(dep.as_str(), by_id, memo) + 1)
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        memo.insert(id, depth);
        depth
    }

    let mut memo = BTreeMap::new();
    let mut max_non_dest = 0usize;
    for node in &map.nodes {
        if node.category != MapNodeCategory::Destination {
            let d = depth_of(node.id.as_str(), by_id, &mut memo);
            max_non_dest = max_non_dest.max(d);
        }
    }
    let dest_layer = if map.nodes.len() > 1 {
        max_non_dest + 1
    } else {
        0
    };
    let mut layers = vec![Vec::new(); dest_layer + 1];
    for node in &map.nodes {
        let layer = if node.category == MapNodeCategory::Destination {
            dest_layer
        } else {
            memo.get(node.id.as_str()).copied().unwrap_or(0)
        };
        layers[layer].push(node.id.clone());
    }
    layers
}

fn compute_critical_hops(map: &KnowledgeMap, by_id: &BTreeMap<&str, &MapNode>) -> usize {
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for node in &map.nodes {
        for dep in &node.blocked_by {
            children
                .entry(dep.as_str())
                .or_default()
                .push(node.id.as_str());
        }
    }
    fn longest<'a>(
        id: &'a str,
        by_id: &BTreeMap<&'a str, &'a MapNode>,
        children: &BTreeMap<&'a str, Vec<&'a str>>,
        memo: &mut BTreeMap<&'a str, usize>,
    ) -> usize {
        if let Some(&v) = memo.get(id) {
            return v;
        }
        let Some(node) = by_id.get(id) else {
            return 0;
        };
        let weight = usize::from(
            node.category != MapNodeCategory::Destination
                && !matches!(node.status, NodeStatus::Done | NodeStatus::Excluded),
        );
        let best_child = children
            .get(id)
            .into_iter()
            .flatten()
            .map(|child| longest(child, by_id, children, memo))
            .max()
            .unwrap_or(0);
        let total = weight + best_child;
        memo.insert(id, total);
        total
    }
    let mut memo = BTreeMap::new();
    map.nodes
        .iter()
        .map(|node| longest(node.id.as_str(), by_id, &children, &mut memo))
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 场景：验证 `MapMetrics::known_remaining` 扣除未展开迷雾、`active_total` 扣除已排除节点，避免 UI 与 `+ N 迷雾` 或雷达总进度分母重复计数。
    /// 预期：总非终点 7、完成 2、迷雾 1、已排除 1 -> `remaining_count=4`、`known_remaining()=3`、`active_total()=6`。
    #[test]
    fn metrics_known_remaining_and_active_total_avoid_double_counting() {
        let m = MapMetrics {
            total_non_dest: 7,
            done_count: 2,
            remaining_count: 4,
            fog_count: 1,
            excluded_count: 1,
            ..MapMetrics::default()
        };
        assert_eq!(m.known_remaining(), 3, "known_remaining 必须扣除未展开迷雾");
        assert_eq!(m.active_total(), 6, "active_total 必须扣除已排除节点");
    }
}
