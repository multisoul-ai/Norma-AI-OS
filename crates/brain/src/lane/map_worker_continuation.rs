//! 推进图唯一 ACP Worker 的纯域层续跑决策状态机：
//! 区分人工关卡/用户暂停/无进展停滞/远端取消与仍有可执行 AI 步骤的提前回合结束。

use norma::protocol::{KnowledgeMap, MapNodeCategory, NodeActor, NodeStatus};

/// 连续无进展回合最多自动续推次数；第 3 次仍无进展则暂停并展示原因。
pub const MAX_NO_PROGRESS_CONTINUES: u32 = 2;
pub const PAUSE_REASON_REVIEW: &str = "staff.map_worker.pause_review";
pub const ERROR_MAP_LOAD: &str = "staff.map_worker.map_load_failed";
pub const PAUSE_REASON_HITL: &str = "staff.map_worker.pause_hitl";
pub const PAUSE_REASON_USER: &str = "staff.map_worker.pause_user";
pub const PAUSE_REASON_STALLED_NO_PROGRESS: &str = "staff.map_worker.pause_stalled_no_progress";
pub const PAUSE_REASON_UNAPPROVED: &str = "staff.map_worker.pause_unapproved";
pub const PAUSE_REASON_NODE_FAILED: &str = "staff.map_worker.pause_node_failed";
pub const ERROR_REMOTE_CANCELLED: &str = "staff.map_worker.remote_cancelled";

/// 返回当前推进图中可由唯一 ACP MapWorker 立即继续推进的 AI 节点 ID。
/// 排除人工节点、终点、失败节点、待答提问节点与前置未满足的节点。
pub fn actionable_ai_node_ids(map: &KnowledgeMap) -> Vec<String> {
    let dep_satisfied = |dep: &str| {
        map.nodes
            .iter()
            .find(|n| n.id == dep)
            .is_some_and(|n| matches!(n.status, NodeStatus::Done | NodeStatus::Excluded))
    };
    map.nodes
        .iter()
        .filter(|n| {
            if n.actor != NodeActor::Ai
                || n.category == MapNodeCategory::Destination
                || n.pending_question_id.is_some()
            {
                return false;
            }
            if n.status == NodeStatus::Running || n.status == NodeStatus::Ready {
                return true;
            }
            n.category == MapNodeCategory::Fog
                && n.status == NodeStatus::Pending
                && n.blocked_by.iter().all(|dep| dep_satisfied(dep))
        })
        .map(|n| n.id.clone())
        .collect()
}

/// 单回合前后进度快照：仅 `Ready -> Running` 或改备注不算实质进展，避免空转无限续推。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MapProgressSnapshot {
    pub revision: u64,
    pub done_count: usize,
    pub fog_count: usize,
    pub non_dest_count: usize,
    pub failed_count: usize,
}

impl MapProgressSnapshot {
    pub fn from_map(map: &KnowledgeMap) -> Self {
        let mut done_count = 0;
        let mut fog_count = 0;
        let mut non_dest_count = 0;
        let mut failed_count = 0;
        for node in &map.nodes {
            if node.category == MapNodeCategory::Destination {
                continue;
            }
            non_dest_count += 1;
            match node.status {
                NodeStatus::Done => done_count += 1,
                NodeStatus::Failed => failed_count += 1,
                _ => {}
            }
            if node.category == MapNodeCategory::Fog
                && !matches!(node.status, NodeStatus::Done | NodeStatus::Excluded)
            {
                fog_count += 1;
            }
        }
        Self {
            revision: map.revision,
            done_count,
            fog_count,
            non_dest_count,
            failed_count,
        }
    }

    pub fn made_progress_since(&self, before: &Self) -> bool {
        self.done_count > before.done_count || self.fog_count < before.fog_count
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TurnOutcomeKind {
    Completed,
    UserCancelled,
    RequestDeclined,
    RemoteCancelled,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TurnSettlement {
    AutoContinue {
        prompt: String,
        actionable_node_ids: Vec<String>,
        attempt: u32,
        no_progress_attempts: u32,
    },
    Completed,
    Paused {
        reason_code: &'static str,
        detail: Option<String>,
    },
    Failed {
        reason_code: &'static str,
    },
}

impl TurnSettlement {
    pub fn format_pause_reason(reason_code: &'static str, detail: Option<&str>) -> String {
        match detail.map(str::trim).filter(|s| !s.is_empty()) {
            Some(extra) => format!("{reason_code}\n{extra}"),
            None => reason_code.to_owned(),
        }
    }
}

/// 无进展预算跨回合保留，只有实质进展才能清零。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ContinuationTracker {
    pub no_progress_continues: u32,
    pub total_continues: u32,
}

impl ContinuationTracker {
    pub fn decide_after_turn(
        &mut self,
        before: &MapProgressSnapshot,
        after_map: &KnowledgeMap,
        outcome: TurnOutcomeKind,
        last_reply: &str,
    ) -> TurnSettlement {
        if outcome == TurnOutcomeKind::UserCancelled {
            return TurnSettlement::Paused {
                reason_code: PAUSE_REASON_USER,
                detail: None,
            };
        }
        let dest_done = after_map
            .nodes
            .iter()
            .any(|n| n.category == MapNodeCategory::Destination && n.status == NodeStatus::Done);
        if dest_done {
            return TurnSettlement::Completed;
        }
        if !after_map.execution_approved {
            return TurnSettlement::Paused {
                reason_code: PAUSE_REASON_UNAPPROVED,
                detail: None,
            };
        }
        let actionable = actionable_ai_node_ids(after_map);
        if actionable.is_empty() {
            if ready_for_review(after_map) {
                return TurnSettlement::Paused {
                    reason_code: PAUSE_REASON_REVIEW,
                    detail: None,
                };
            }
            if outcome == TurnOutcomeKind::RemoteCancelled {
                return TurnSettlement::Failed {
                    reason_code: ERROR_REMOTE_CANCELLED,
                };
            }
            let has_waiting_human = after_map.nodes.iter().any(|n| {
                matches!(n.actor, NodeActor::Hitl | NodeActor::Me)
                    && matches!(n.status, NodeStatus::Ready | NodeStatus::WaitingHitl)
            });
            let failed_titles = titles_for_status(after_map, NodeStatus::Failed);
            if !failed_titles.is_empty() && !has_waiting_human {
                return TurnSettlement::Paused {
                    reason_code: PAUSE_REASON_NODE_FAILED,
                    detail: Some(failed_titles.join("、")),
                };
            }
            return TurnSettlement::Paused {
                reason_code: PAUSE_REASON_HITL,
                detail: None,
            };
        }
        if outcome == TurnOutcomeKind::RequestDeclined {
            return TurnSettlement::Failed {
                reason_code: "staff.map_worker.request_declined",
            };
        }
        let after_snap = MapProgressSnapshot::from_map(after_map);
        let made_progress =
            outcome == TurnOutcomeKind::Completed && after_snap.made_progress_since(before);
        if !made_progress && self.no_progress_continues >= MAX_NO_PROGRESS_CONTINUES {
            if outcome == TurnOutcomeKind::RemoteCancelled {
                return TurnSettlement::Failed {
                    reason_code: ERROR_REMOTE_CANCELLED,
                };
            }
            return TurnSettlement::Paused {
                reason_code: PAUSE_REASON_STALLED_NO_PROGRESS,
                detail: Some(build_stall_detail(after_map, &actionable, last_reply)),
            };
        }
        self.total_continues = self.total_continues.saturating_add(1);
        if made_progress {
            self.no_progress_continues = 0;
        } else {
            self.no_progress_continues += 1;
        }
        let prompt =
            build_auto_continue_prompt(after_map, &actionable, outcome, self.no_progress_continues);
        TurnSettlement::AutoContinue {
            prompt,
            actionable_node_ids: actionable,
            attempt: self.total_continues,
            no_progress_attempts: self.no_progress_continues,
        }
    }
}

pub fn ready_for_review(map: &KnowledgeMap) -> bool {
    if let Some(host) = &map.host_schedule {
        if host.version != 1
            || host.control != norma::protocol::HostControl::AwaitingAcceptance
            || host.attempt.is_some()
        {
            return false;
        }
    }
    map.execution_approved
        && map
            .nodes
            .iter()
            .any(|n| n.id == map.destination_id && n.status == NodeStatus::Ready)
        && map.nodes.iter().all(|n| {
            n.pending_question_id.is_none()
                && (n.id == map.destination_id
                    || matches!(n.status, NodeStatus::Done | NodeStatus::Excluded))
        })
}

fn titles_for_ids(map: &KnowledgeMap, ids: &[String]) -> Vec<String> {
    ids.iter()
        .map(|id| {
            map.nodes
                .iter()
                .find(|n| n.id == *id)
                .map(|n| n.title.clone())
                .unwrap_or_else(|| id.clone())
        })
        .collect()
}

fn titles_for_status(map: &KnowledgeMap, status: NodeStatus) -> Vec<String> {
    map.nodes
        .iter()
        .filter(|n| n.actor == NodeActor::Ai && n.status == status)
        .map(|n| n.title.clone())
        .collect()
}

fn build_stall_detail(map: &KnowledgeMap, actionable: &[String], last_reply: &str) -> String {
    let nodes = titles_for_ids(map, actionable).join("、");
    let excerpt: String = last_reply
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(180)
        .collect();
    if excerpt.is_empty() {
        format!("未完成 AI 节点：{nodes}")
    } else {
        format!("未完成 AI 节点：{nodes}；最后说明：{excerpt}")
    }
}

fn build_auto_continue_prompt(
    map: &KnowledgeMap,
    actionable: &[String],
    outcome: TurnOutcomeKind,
    no_progress_attempts: u32,
) -> String {
    let list: Vec<String> = actionable
        .iter()
        .map(|id| {
            let title = map
                .nodes
                .iter()
                .find(|n| n.id == *id)
                .map(|n| n.title.as_str())
                .unwrap_or(id.as_str());
            format!("- {title} (`{id}`)")
        })
        .collect();
    let cause = if outcome == TurnOutcomeKind::RemoteCancelled {
        "上一回合被适配器意外取消/中断，但并非用户暂停。"
    } else {
        "上一回合提前结束，但推进图上仍有未完成的授权 AI 节点。"
    };
    let retry_note = if no_progress_attempts > 0 {
        format!("（连续无实质进展自动续推 {no_progress_attempts}/{MAX_NO_PROGRESS_CONTINUES}）")
    } else {
        String::new()
    };
    format!(
        "【自动续推】（推进图 `{}` 当前 rev={}）{cause}{retry_note}\n\
仍可继续推进的 AI 节点：\n{}\n\n\
请先核实运行中节点与外部操作结果，已有 PR 直接复用，禁止重复提交或发布。先做不依赖阻塞项的步骤，继续推进这些 AI 节点并调用 `norma brain map set-node-status` 实时结案（可先调 `norma brain map get {}` 核对最新 rev）。\n\
工具权限由宿主处理，不另行询问。若遇到可恢复问题请自行安全处理。若工具被拒绝或环境受限且确实无法继续，请显式调用 `set-node-status --status failed --reason '<具体阻塞原因>'` 并集中说明阻碍与所需授权，不要空转或只回进度说明。",
        map.id,
        map.revision,
        list.join("\n"),
        map.id
    )
}
