//! 知识地图纯域引擎（零 GPUI、零 SQLite）：
//! 负责 DAG 校验、环检测、拓扑分层、迷雾展开与排除的依赖重写、三方写权限硬守卫及运行时联动。

mod dag;
pub mod delivery;
pub mod draft;
pub mod hosted;
mod ops;
mod quality;
mod runtime_sync;
mod transitions;

use norma::protocol::KnowledgeMap;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub use dag::{compute_metrics, recompute_readiness, validate_dag, MapMetrics};
pub use ops::{apply_patch, create_map};
pub use runtime_sync::{
    attach_proposal, bind_worker, clear_proposal, clear_worker_question, has_actionable_ai_work,
    mark_worker_failed, mark_worker_finished_pending_review, reconcile_orphaned_running_nodes,
    recover_unconfirmed_worker, set_worker_question, user_complete_node, user_exclude_node,
    user_restore_node, validate_dispatchable,
};
pub use transitions::{expand_fog, set_node_status, set_node_status_as_worker, NodeStatusUpdate};

/// 当前桌面工作空间内所有项目画布（包含休眠未加载项目）的 `area_id -> 显示名称` 索引。
#[derive(Clone, Debug, Default)]
pub struct WorkspaceAreaCatalog {
    pub areas: BTreeMap<String, String>,
}

impl WorkspaceAreaCatalog {
    pub fn from_pairs<I, K, V>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self {
            areas: pairs
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        }
    }

    pub fn name_of(&self, area_id: &str) -> Option<&str> {
        self.areas.get(area_id).map(String::as_str)
    }

    /// 按规范 `area_id` 或唯一匹配的项目显示名（忽略大小写）解析当前工作空间项目。
    pub fn resolve(&self, raw: &str) -> Option<(String, String)> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(name) = self.areas.get(trimmed) {
            return Some((trimmed.to_owned(), name.clone()));
        }
        let mut matches = self
            .areas
            .iter()
            .filter(|(_, name)| name.eq_ignore_ascii_case(trimmed));
        let (id, name) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some((id.clone(), name.clone()))
    }

    pub fn valid_ids(&self) -> Vec<String> {
        self.areas.keys().cloned().collect()
    }
}

/// 面向 AI 当轮自纠的结构化地图错误。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MapError {
    pub code: String,
    pub details: String,
    pub hint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_revision: Option<u64>,
}

impl MapError {
    pub fn new(
        code: impl Into<String>,
        details: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            details: details.into(),
            hint: hint.into(),
            current_revision: None,
        }
    }

    pub fn conflict(expected: u64, current: u64) -> Self {
        Self {
            code: "map.conflict_revision".into(),
            details: format!("expected revision {expected}, current revision is {current}"),
            hint: format!("Call `norma brain map get` and retry with --rev {current}"),
            current_revision: Some(current),
        }
    }

    pub fn to_receipt_json(&self) -> Value {
        json!({
            "ok": false,
            "code": self.code,
            "details": self.details,
            "hint": self.hint,
            "current_revision": self.current_revision,
        })
    }
}

/// 地图写操作成功回执。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MapReceipt {
    pub ok: bool,
    pub map_id: String,
    pub revision: u64,
    pub remaining_count: usize,
    pub fog_count: usize,
    pub frontier: Vec<String>,
    pub layers: Vec<Vec<String>>,
    pub changed_node_ids: Vec<String>,
}

impl MapReceipt {
    pub fn from_map(map: &KnowledgeMap, changed_node_ids: Vec<String>) -> Self {
        let metrics = compute_metrics(map);
        Self {
            ok: true,
            map_id: map.id.clone(),
            revision: map.revision,
            remaining_count: metrics.remaining_count,
            fog_count: metrics.fog_count,
            frontier: metrics.frontier,
            layers: metrics.layers,
            changed_node_ids,
        }
    }
}
