use super::{KnowledgeMap, NodeStatus};
impl KnowledgeMap {
    /// Legacy maps without an explicit execution grant retain their original manual checkpoint.
    pub fn automatic_delivery(&self) -> bool {
        self.execution_approved
            && self
                .worker_config
                .as_ref()
                .and_then(|config| config.grant.as_ref())
                .is_some()
    }

    /// Progress writes and read receipts do not alter the plan the user saw.
    pub fn same_plan(&self, other: &Self) -> bool {
        self.id == other.id
            && self.wish_id == other.wish_id
            && self.area_id == other.area_id
            && self.destination_id == other.destination_id
            && self.destination_summary == other.destination_summary
            && self.notes == other.notes
            && self.nodes.len() == other.nodes.len()
            && self.nodes.iter().zip(&other.nodes).all(|(a, b)| {
                a.id == b.id
                    && a.title == b.title
                    && a.question_or_goal == b.question_or_goal
                    && a.category == b.category
                    && a.actor == b.actor
                    && a.area_id == b.area_id
                    && a.blocked_by == b.blocked_by
                    && (a.status == NodeStatus::Excluded) == (b.status == NodeStatus::Excluded)
            })
    }
}

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Delivery {
    pub changes: Vec<Requirement>,
    pub rounds: Vec<Correction>,
    pub blocked: Option<String>,
    /// A rejected submission is a rework baseline, never an accepted version.
    pub rejected: Option<Delivered>,
    pub defects: Vec<String>,
    pub defect_reasons: std::collections::BTreeMap<String, String>,
    pub versions: Vec<Delivered>,
    pub target: Option<String>,
    pub retired: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Requirement {
    pub id: String,
    pub node: String,
    pub before: String,
    pub after: String,
    pub revision: u64,
    pub received: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    pub revision: u64,
    pub nodes: Vec<String>,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Delivered {
    pub revision: u64,
    pub nodes: Vec<super::MapNode>,
    pub report: String,
    pub rounds: Vec<Correction>,
    pub files: std::collections::BTreeMap<String, String>,
}

impl Delivery {
    pub fn rework_baseline(&self) -> Option<&Delivered> {
        self.rejected.as_ref().or_else(|| self.versions.last())
    }
}
