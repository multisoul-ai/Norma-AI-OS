//! 工作空间愿望清单 UI 状态与纯函数协调：版本号单调合并、运行中保护、删除后焦点迁移与恢复可见性。

use super::workspace_state::{StaffRightTab, WishFilter, WorkspaceStaffState};
use norma::protocol::{KnowledgeMap, NodeStatus, NodeWorkerState, Wish, WishOwner, WishStatus};

/// 阻止删除运行中愿望的保护原因（不中断任何任务）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WishRunningReason {
    ActiveNodes(usize),
    ActiveTurn,
    PendingDispatch,
}

/// 串行排队执行的愿望写操作，保证同工作空间快速连续操作按用户意图顺序落盘。
#[derive(Clone, Debug)]
pub(crate) enum PendingWishOp {
    Create {
        ws_id: String,
        title: String,
        owner: WishOwner,
        area_id: Option<String>,
        project_name: Option<String>,
    },
    ToggleOwner {
        ws_id: String,
        wish_id: String,
    },
    SetStatus {
        ws_id: String,
        wish_id: String,
        status: WishStatus,
        stop_workers: bool,
    },
    Delete {
        ws_id: String,
        confirmed: Wish,
        prev_visible_order: Vec<String>,
        was_effectively_focused: bool,
    },
    Restore {
        ws_id: String,
        wish_id: String,
    },
}

impl PendingWishOp {
    pub(crate) fn workspace_id(&self) -> &str {
        match self {
            Self::Create { ws_id, .. }
            | Self::SetStatus { ws_id, .. }
            | Self::ToggleOwner { ws_id, .. }
            | Self::Delete { ws_id, .. }
            | Self::Restore { ws_id, .. } => ws_id,
        }
    }
}

/// 合并发送的消息只有一个主意图，关联的每条愿望都要保护到该轮结束。
#[derive(Default)]
pub(crate) struct WishTurn {
    pub next: Vec<String>,
    pub active: Vec<String>,
    writing: Vec<std::sync::Arc<Vec<String>>>,
}

impl WishTurn {
    pub fn is_writing(&self) -> bool {
        !self.writing.is_empty()
    }
    pub fn begin(&mut self, target: Option<&str>) -> std::sync::Arc<Vec<String>> {
        let mut ids = std::mem::take(&mut self.next);
        if ids.is_empty() {
            ids.extend(target.map(str::to_owned));
        }
        let batch = std::sync::Arc::new(ids);
        self.writing.push(batch.clone());
        batch
    }

    pub fn finish(&mut self, batch: &std::sync::Arc<Vec<String>>, started: bool) {
        self.writing
            .retain(|item| !std::sync::Arc::ptr_eq(item, batch));
        if started {
            self.active.extend(batch.iter().cloned());
        }
    }

    fn contains(&self, id: &str) -> bool {
        self.active
            .iter()
            .chain(self.writing.iter().flat_map(|batch| batch.iter()))
            .any(|w| w == id)
    }
}

/// 节点交卷和整张推进图到达终点都需要验收，同一愿望只计一次。
pub(super) fn map_awaits_review(map: &KnowledgeMap) -> bool {
    brain::lane::map_worker_continuation::ready_for_review(map)
        || map.nodes.iter().any(|node| {
            node.status == NodeStatus::Running
                && node.worker_state == Some(NodeWorkerState::FinishedPendingReview)
        })
}

impl WorkspaceStaffState {
    pub(super) fn radar_progress(&self) -> (usize, usize, usize) {
        let mut done = 0;
        let mut total = 0;
        let mut reviews = 0;
        for wish in &self.wishes {
            match wish.status {
                WishStatus::Archived => continue,
                WishStatus::Done => done += 1,
                WishStatus::Open => {
                    let map = wish.map_id.as_ref().and_then(|id| self.maps.get(id));
                    reviews += usize::from(map.is_some_and(map_awaits_review));
                }
            }
            total += 1;
        }
        (done, total, reviews)
    }

    pub(super) fn show_radar(&mut self) {
        self.focused_wish_id = None;
        self.focused_map_id = None;
        self.selected_node_id = None;
        self.map_expanded = false;
        self.map_worker_drawer_open = false;
        self.right_tab = StaffRightTab::Radar;
    }

    pub(crate) fn show_wish(&mut self, wish_id: String, map_id: Option<String>) {
        self.focused_wish_id = Some(wish_id);
        self.focused_map_id = map_id;
        self.selected_node_id = None;
        self.map_worker_drawer_open = false;
        self.right_tab = StaffRightTab::KnowledgeMap;
    }

    pub(super) fn show_map_node(&mut self, map_id: String, node_id: String) {
        if let Some(map) = self.maps.get(&map_id) {
            self.show_wish(map.wish_id.clone(), Some(map_id));
            self.selected_node_id = Some(node_id);
        }
    }

    pub(crate) fn wish_has_map_work(&self, wish: &Wish) -> bool {
        wish.map_id.as_ref().is_some_and(|id| {
            self.map_worker_runs
                .get(id)
                .is_some_and(|r| r.status.is_active())
                || self
                    .maps
                    .get(id)
                    .and_then(|m| m.host_schedule.as_ref())
                    .is_some_and(|s| {
                        s.attempt.is_some()
                            || matches!(
                                s.control,
                                norma::protocol::HostControl::Enabled
                                    | norma::protocol::HostControl::Paused
                            )
                    })
        })
    }

    pub fn apply_wishes_snapshot(&mut self, wishes: Vec<Wish>, version: u64) -> bool {
        if version < self.wishes_store_version {
            return false;
        }
        self.wishes_store_version = version;
        self.wishes = wishes;
        let inactive = |id: &str| {
            !self
                .wishes
                .iter()
                .any(|w| w.id == id && w.status != WishStatus::Archived)
        };
        if self.attached_wish_id.as_deref().is_some_and(inactive) {
            self.attached_wish_id = None;
        }
        if self
            .wish_complete_confirm
            .as_ref()
            .is_some_and(|c| inactive(&c.wish_id))
        {
            self.wish_complete_confirm = None;
        }
        if self
            .wish_delete_confirm
            .as_ref()
            .is_some_and(|w| !self.wishes.contains(w))
        {
            self.wish_delete_confirm = None;
            self.wish_error = Some(ui::i18n::message("staff.wishes.delete_changed", &[]));
        }
        if self.focused_map_id.as_ref().is_some_and(|id| {
            self.wishes
                .iter()
                .any(|w| w.status == WishStatus::Archived && w.map_id.as_ref() == Some(id))
        }) {
            self.focused_map_id = None;
            self.selected_node_id = None;
        }
        if self.focused_wish_id.as_deref().is_some_and(inactive) {
            self.focused_wish_id = None;
            self.focused_map_id = None;
            self.selected_node_id = None;
        }
        true
    }

    /// 检查愿望是否处于运行中（活跃/待答节点、未结束 Worker、待派发或当前幕僚回合），用于阻止误删且不中断任务。
    pub fn wish_running_protection(&self, wish_id: &str) -> Option<WishRunningReason> {
        if self.wish_turn.contains(wish_id)
            || (self.generating && self.active_turn_wish_id.as_deref() == Some(wish_id))
        {
            return Some(WishRunningReason::ActiveTurn);
        }
        if self.pending_wake.contains_wish(wish_id) {
            return Some(WishRunningReason::PendingDispatch);
        }
        let wish = self.wishes.iter().find(|w| w.id == wish_id)?;
        let map_id = wish.map_id.as_deref()?;
        if self
            .map_worker_runs
            .get(map_id)
            .is_some_and(|r| r.status.is_active())
        {
            return Some(WishRunningReason::ActiveNodes(1));
        }
        if let Some(map) = self.maps.get(map_id) {
            if map
                .host_schedule
                .as_ref()
                .is_some_and(|s| s.attempt.is_some())
            {
                return Some(WishRunningReason::ActiveNodes(1));
            }
            let active_nodes = map
                .nodes
                .iter()
                .filter(|n| {
                    n.protects_wish_from_deletion()
                        && !(map.host_schedule.is_none()
                            && n.stale_worker_node(self.map_worker_runs.get(map_id)))
                })
                .count();
            if active_nodes > 0 {
                return Some(WishRunningReason::ActiveNodes(active_nodes));
            }
        }
        if let Some(meta) = self.session_meta.as_ref() {
            let active_workers = meta
                .active_workers
                .iter()
                .filter(|w| {
                    w.protects_wish_from_deletion()
                        && w.map_ref.as_ref().is_some_and(|r| r.map_id == map_id)
                })
                .count();
            if active_workers > 0 {
                return Some(WishRunningReason::ActiveNodes(active_workers));
            }
        }
        if self
            .pending_dispatch_after_load
            .iter()
            .any(|req| req.map_id == map_id)
        {
            return Some(WishRunningReason::PendingDispatch);
        }
        None
    }

    pub fn wish_unavailable(&self, id: &str) -> bool {
        self.deleting_wish_id.as_deref() == Some(id)
            || self
                .wishes
                .iter()
                .any(|w| w.id == id && w.status == WishStatus::Archived)
    }

    pub fn proposal_wish_archived(&self, proposal_id: u64) -> bool {
        self.session_meta
            .as_ref()
            .and_then(|meta| meta.active_proposals.iter().find(|p| p.id == proposal_id))
            .and_then(|p| p.map_ref.as_ref())
            .is_some_and(|r| self.is_map_wish_archived(&r.map_id))
    }

    pub fn is_map_wish_archived(&self, map_id: &str) -> bool {
        self.wishes.iter().any(|w| {
            w.map_id.as_deref() == Some(map_id)
                && (w.status == WishStatus::Archived
                    || self.deleting_wish_id.as_ref() == Some(&w.id))
        }) || self
            .maps
            .get(map_id)
            .is_some_and(|map| self.wish_unavailable(&map.wish_id))
    }

    pub fn pending_decision_count(&self) -> usize {
        self.decisions
            .iter()
            .filter(|d| {
                d.state == norma::protocol::DecisionState::Pending
                    && self.focused_wish().is_none_or(|w| {
                        d.map_ref
                            .as_ref()
                            .is_some_and(|r| w.map_id.as_ref() == Some(&r.map_id))
                    })
            })
            .count()
    }

    pub(super) fn filtered_wishes(&self) -> Vec<&Wish> {
        let pulse_area = self.project_pulse_filter.as_deref();
        let filter = self.wish_filter;
        let query = self.wish_query.as_str();
        self.wishes
            .iter()
            .filter(|w| {
                w.status != WishStatus::Archived
                    && pulse_area.is_none_or(|area| w.area_id.as_deref() == Some(area))
                    && (query.is_empty()
                        || w.title.to_lowercase().contains(query)
                        || w.project_name_snapshot
                            .as_ref()
                            .is_some_and(|p| p.to_lowercase().contains(query))
                        || w.map_id
                            .as_ref()
                            .and_then(|id| self.maps.get(id))
                            .is_some_and(|m| {
                                m.nodes
                                    .iter()
                                    .any(|n| n.title.to_lowercase().contains(query))
                            }))
                    && self.status_filter.is_none_or(|group| {
                        w.status == WishStatus::Open && self.matter_group(w) == group
                    })
                    && match filter {
                        WishFilter::All => true,
                        WishFilter::Me => w.owner == WishOwner::Me,
                        WishFilter::Agent => w.owner == WishOwner::Agent,
                    }
            })
            .collect()
    }

    /// 返回当前筛选与展开状态下愿望清单中活跃条目的视觉顺序，用于删除选中项后自然落到相邻项。
    pub fn visible_active_wish_ids(&self) -> Vec<String> {
        let visible = self.filtered_wishes();
        let mut order = Vec::with_capacity(visible.len());
        for w in visible
            .iter()
            .filter(|w| w.status != WishStatus::Done && w.map_id.is_some())
        {
            order.push(w.id.clone());
        }
        for w in visible
            .iter()
            .filter(|w| w.status != WishStatus::Done && w.map_id.is_none())
        {
            order.push(w.id.clone());
        }
        if self.wish_completed_open {
            for w in visible.iter().filter(|w| w.status == WishStatus::Done) {
                order.push(w.id.clone());
            }
        }
        order
    }

    pub fn reconcile_after_wish_deleted(
        &mut self,
        deleted_id: &str,
        deleted_map_id: Option<&str>,
        prev_visible_order: &[String],
        was_effectively_focused: bool,
    ) {
        if self.attached_wish_id.as_deref() == Some(deleted_id) {
            self.attached_wish_id = None;
        }
        if self
            .wish_complete_confirm
            .as_ref()
            .is_some_and(|c| c.wish_id == deleted_id)
        {
            self.wish_complete_confirm = None;
        }
        let focus_affected = (was_effectively_focused
            && self.focused_wish_id.is_none()
            && self.focused_map_id.is_none())
            || self.focused_wish_id.as_deref() == Some(deleted_id)
            || (self.focused_wish_id.is_none()
                && deleted_map_id.is_some()
                && self.focused_map_id.as_deref() == deleted_map_id);
        if !focus_affected {
            return;
        }
        let is_active = |id: &str| {
            self.wishes
                .iter()
                .find(|w| w.id == id && w.status != WishStatus::Archived)
        };
        let next = prev_visible_order
            .iter()
            .position(|id| id == deleted_id)
            .and_then(|pos| {
                prev_visible_order[pos + 1..]
                    .iter()
                    .find_map(|id| is_active(id))
                    .or_else(|| {
                        prev_visible_order[..pos]
                            .iter()
                            .rev()
                            .find_map(|id| is_active(id))
                    })
            })
            .or_else(|| {
                self.wishes
                    .iter()
                    .find(|w| w.status == WishStatus::Open && w.map_id.is_some())
            })
            .or_else(|| self.wishes.iter().find(|w| w.status == WishStatus::Open))
            .or_else(|| {
                self.wishes
                    .iter()
                    .find(|w| w.status != WishStatus::Archived)
            });
        self.focused_wish_id = next.map(|w| w.id.clone());
        self.focused_map_id = next.and_then(|w| w.map_id.clone());
        self.selected_node_id = None;
    }

    pub fn reconcile_after_wish_restored(&mut self, restored: &Wish) {
        if self.project_pulse_filter.is_some() && self.project_pulse_filter != restored.area_id {
            self.project_pulse_filter = None;
        }
        let hidden_by_filter = match self.wish_filter {
            WishFilter::All => false,
            WishFilter::Me => restored.owner != WishOwner::Me,
            WishFilter::Agent => restored.owner != WishOwner::Agent,
        };
        if hidden_by_filter {
            self.wish_filter = WishFilter::All;
        }
        if self.status_filter.is_some_and(|group| {
            restored.status != WishStatus::Open || self.matter_group(restored) != group
        }) {
            self.status_filter = None;
        }
        if !self.wish_query.is_empty()
            && !self.filtered_wishes().iter().any(|w| w.id == restored.id)
        {
            self.wish_query.clear();
            self.wish_search = None;
        }
        if restored.status == WishStatus::Done {
            self.wish_completed_open = true;
        }
        self.show_wish(restored.id.clone(), restored.map_id.clone());
    }
}
