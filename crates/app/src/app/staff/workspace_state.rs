//! 桌面工作空间常驻幕僚单会话 UI 与运行态缓存（权威存储为 `brain::session_store::WorkspaceSessionStore`）。

use brain::lane::workspace_prompt::{PendingWakeQueue, WorkspacePromptCursor};
use brain::session_store::legacy_archive::LegacyArchiveTask;
use brain::session_store::segments::SessionMessageRecord;
use brain::session_store::StaffSessionMeta;
use gpui::{Entity, ListAlignment, ListState};
use norma::protocol::{
    DecisionRecord, KnowledgeMap, MapNode, NodeStatus, StaffReply, Wish, WishOwner, WishStatus,
};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{atomic::AtomicBool, Arc};
use std::time::{Duration, Instant};
use ui::component::input::InputState;

pub(crate) const MAP_HIGHLIGHT_DURATION: Duration = Duration::from_millis(2500);
pub(crate) const MSG_HIGHLIGHT_DURATION: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum StaffRightTab {
    #[default]
    KnowledgeMap,
    Files,
    Decisions,
    Radar,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum StaffRightPaneMode {
    #[default]
    Staff,
    ContentDrawer,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum WishFilter {
    #[default]
    All,
    Me,
    Agent,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum DecisionFilter {
    #[default]
    All,
    ThisGoal,
    Pending,
    Autonomous,
    Manual,
}

pub(crate) use super::wish_state::PendingWishOp;

/// 跨工作空间安全排空的幕僚模型偏好写盘任务（切换工作空间后继续按序落盘）。
#[derive(Clone, Debug)]
pub(crate) struct PendingModelPreferenceSave {
    pub ws_id: String,
    pub epoch: u64,
    pub kind: brain::BackendKind,
    pub selection: brain::session_store::preferences::WorkspaceModelOverride,
    pub store: Arc<brain::session_store::WorkspaceSessionStore>,
}

/// 勾选含在跑 Worker 愿望时的二选一确认弹窗状态（D12）。
#[derive(Clone, Debug)]
pub(crate) struct WishCompleteConfirm {
    pub wish_id: String,
    pub wish_title: String,
    pub running_workers: usize,
}

/// 知识地图 `Ready`/`Failed` AI 节点派发请求（兼容手动直派、自动续推与单 Worker 复用）。
#[derive(Clone, Debug)]
pub(crate) struct NodeDispatchConfirm {
    pub map_id: String,
    pub node_id: String,
    pub node_title: String,
    pub area_id: String,
    pub agent: String,
    pub model: Option<String>,
    pub prompt: String,
    pub reuse_worker_dispatch_id: Option<String>,
    pub autonomous: bool,
}

/// 后台 `norma present` 到达时的非侵入 Toast（不打断幕僚右栏，点「查看」才切内容抽屉）。
#[derive(Clone, Debug)]
pub(crate) struct PresentToast {
    pub title: String,
    pub created_at: Instant,
}

/// 推进图 ACP Worker 发起的目录外/高危权限挂起请求（在幕僚聊天流展示，点允许/拒绝原路回传）。
pub(crate) struct PendingMapWorkerPermission {
    pub request_id: String,
    pub map_id: String,
    pub tool: String,
    pub summary: String,
    pub reason: String,
    pub reply_tx: std::sync::mpsc::Sender<brain::acp::worker_hosts::WorkerPermissionReply>,
}

/// 推进图 ACP Worker 发起的原生提问挂起请求（在幕僚聊天流展示，提交答案原路回传）。
pub(crate) struct PendingMapWorkerQuestion {
    pub question_id: String,
    pub map_id: String,
    pub items: Vec<norma::protocol::QuestionItem>,
    pub selected: BTreeMap<String, Vec<String>>,
    pub reply_tx: std::sync::mpsc::Sender<brain::acp::worker_hosts::WorkerQuestionReply>,
}

#[derive(Default)]
pub(crate) struct WorkerRequests {
    pub permissions: Vec<PendingMapWorkerPermission>,
    pub questions: Vec<PendingMapWorkerQuestion>,
}

pub(crate) struct WorkspaceStaffState {
    pub loaded_workspace_id: Option<String>,
    pub loading: bool,
    pub session_meta: Option<StaffSessionMeta>,
    pub messages: Vec<SessionMessageRecord>,
    pub has_more_messages: bool,
    pub loading_more_messages: bool,
    pub list_state: ListState,
    #[cfg(test)]
    pub message_render_count: usize,
    pub(super) message_view: Option<Entity<super::workspace_chat::StaffMessages>>,
    pub wishes: Vec<Wish>,
    pub wishes_store_version: u64,
    pub wish_turn: super::wish_state::WishTurn,
    pub deleting_wish_id: Option<String>,
    pub wish_op_running: Option<Arc<()>>,
    pub pending_wish_ops: VecDeque<PendingWishOp>,
    pub maps: BTreeMap<String, KnowledgeMap>,
    pub decisions: Vec<DecisionRecord>,
    pub legacy_archive: Vec<LegacyArchiveTask>,
    pub legacy_loaded: bool,
    pub legacy_archive_trigger: Option<gpui::FocusHandle>,
    pub selected_legacy_task: Option<usize>,
    pub focused_wish_id: Option<String>,
    pub focused_map_id: Option<String>,
    pub selected_node_id: Option<String>,
    pub right_tab: StaffRightTab,
    pub right_mode: StaffRightPaneMode,
    pub right_pane_open: bool,
    pub narrow_drawer_open: bool,
    pub map_expanded: bool,
    pub map_fit_to_view: bool,
    pub map_pan: (f32, f32),
    pub map_drag_anchor: Option<(f32, f32)>,
    pub expanded_decisions_open: bool,
    pub decisions_gist_open: bool,
    pub critical_path_only: bool,
    pub excluded_nodes_open: bool,
    pub wish_completed_open: bool,
    pub wish_deleted_open: bool,
    pub memory_card_open: bool,
    pub composer_target_area_id: Option<String>,
    pub expanded_decision_why: std::collections::BTreeSet<String>,
    pub policy_ask_overrides: std::collections::BTreeSet<String>,
    pub wish_filter: WishFilter,
    pub filter_open: bool,
    pub status_filter: Option<usize>,
    pub decision_filter: DecisionFilter,
    pub radar_filter: DecisionFilter,
    pub project_pulse_filter: Option<String>,
    pub wish_draft_owner: WishOwner,
    pub wish_draft_area_id: Option<String>,
    pub wish_search: Option<Entity<InputState>>,
    pub wish_query: String,
    pub wish_input: Option<Entity<InputState>>,
    pub wish_complete_confirm: Option<WishCompleteConfirm>,
    pub wish_delete_confirm: Option<Wish>,
    pub wish_error: Option<ui::i18n::LocalizedText>,
    pub node_dispatch_confirm: Option<NodeDispatchConfirm>,
    pub attached_wish_id: Option<String>,
    pub drafts: super::drafts::DraftState,
    pub pending_wake: PendingWakeQueue,
    pub queued_model_snapshots:
        VecDeque<brain::session_store::preferences::WorkspaceStaffPreferences>,
    pub model_preferences: brain::session_store::preferences::WorkspaceStaffPreferences,
    pub model_preferences_persisted: brain::session_store::preferences::WorkspaceStaffPreferences,
    pub model_preferences_touched: std::collections::HashSet<&'static str>,
    pub model_preferences_saving: Option<Arc<()>>,
    pub model_preferences_pending_saves: VecDeque<PendingModelPreferenceSave>,
    pub workspace_epoch: u64,
    pub prompt_cursor: Option<WorkspacePromptCursor>,
    pub generating: bool,
    pub summarizing: bool,
    pub active_turn_round: u64,
    pub turn_errors: HashMap<Option<String>, ui::i18n::LocalizedText>,
    pub active_turn_wish_id: Option<String>,
    pub(crate) active_explanation: Option<norma::protocol::MessageIntent>,
    pub turn_cancel: Option<Arc<AtomicBool>>,
    pub summary_cancel: Option<Arc<AtomicBool>>,
    pub streaming_reply: Option<StaffReply>,
    pub present_toast: Option<PresentToast>,
    pub highlighted_message: Option<(u64, Instant)>,
    pub highlighted_nodes: HashMap<(String, String), Instant>,
    pub pending_dispatch_after_load: Vec<NodeDispatchConfirm>,
    /// 建图推进决策卡或提案卡上用户暂选的智能体类型（key 为 `map_id` 或 `proposal:<id>`）。
    pub approval_agent_draft: HashMap<String, String>,
    /// 推进决策卡或顶部换引擎菜单暂选的模型（key 为 `map_id`）。
    pub approval_model_draft: HashMap<String, Option<String>>,
    /// 推进决策卡或顶部换引擎菜单暂选的思考强度（key 为 `map_id`）。
    pub approval_effort_draft: HashMap<String, Option<String>>,
    /// 每张推进图独立落盘的唯一 ACP Worker 运行态缓存（来自 `.worker.json` 与实时事件）。
    pub user_paused_workers: std::collections::BTreeSet<String>,
    pub worker_event_runs: BTreeMap<String, String>,
    pub map_worker_runs: BTreeMap<String, norma::protocol::MapWorkerRun>,
    /// 每张推进图独立落盘的轻量 ACP 执行轨迹缓存（来自 `.trace.jsonl` 与实时事件）。
    pub(super) trace_view: Option<Entity<super::trace_list::TraceList>>,
    pub map_worker_traces: BTreeMap<String, Vec<norma::protocol::MapWorkerTraceEntry>>,
    /// 推进图顶部唯一 Worker 实时执行流抽屉是否展开。
    pub map_worker_drawer_open: bool,
    /// 执行流抽屉底部的补充指令输入框。
    pub map_worker_input: Option<Entity<InputState>>,
    /// 回复通道属于对应工作空间的 Worker，切换视图时仍要保活。
    pub worker_requests: BTreeMap<String, WorkerRequests>,
    /// 斜杠技能菜单、选中技能胶囊、`/clear` 确认弹窗与会话代际守卫状态。
    pub slash: super::slash_menu::StaffSlashState,
}

impl Default for WorkspaceStaffState {
    fn default() -> Self {
        Self {
            loaded_workspace_id: None,
            loading: false,
            session_meta: None,
            messages: Vec::new(),
            has_more_messages: false,
            loading_more_messages: false,
            message_view: None,
            #[cfg(test)]
            message_render_count: 0,
            list_state: ListState::new(0, ListAlignment::Bottom, gpui::px(600.)),
            wishes: Vec::new(),
            wishes_store_version: 0,
            wish_turn: Default::default(),
            deleting_wish_id: None,
            wish_op_running: None,
            pending_wish_ops: VecDeque::new(),
            maps: BTreeMap::new(),
            decisions: Vec::new(),
            legacy_archive: Vec::new(),
            legacy_loaded: false,
            legacy_archive_trigger: None,
            selected_legacy_task: None,
            focused_wish_id: None,
            focused_map_id: None,
            selected_node_id: None,
            right_tab: StaffRightTab::KnowledgeMap,
            right_mode: StaffRightPaneMode::Staff,
            right_pane_open: true,
            narrow_drawer_open: false,
            map_expanded: false,
            map_fit_to_view: true,
            map_pan: (0.0, 0.0),
            map_drag_anchor: None,
            expanded_decisions_open: false,
            decisions_gist_open: false,
            critical_path_only: false,
            excluded_nodes_open: false,
            wish_completed_open: false,
            wish_deleted_open: false,
            memory_card_open: false,
            composer_target_area_id: None,
            expanded_decision_why: std::collections::BTreeSet::new(),
            policy_ask_overrides: std::collections::BTreeSet::new(),
            wish_filter: WishFilter::All,
            filter_open: false,
            status_filter: None,
            decision_filter: DecisionFilter::All,
            radar_filter: DecisionFilter::All,
            project_pulse_filter: None,
            wish_draft_owner: WishOwner::Agent,
            wish_draft_area_id: None,
            wish_search: None,
            wish_query: String::new(),
            wish_input: None,
            wish_complete_confirm: None,
            wish_delete_confirm: None,
            wish_error: None,
            node_dispatch_confirm: None,
            attached_wish_id: None,
            drafts: Default::default(),
            pending_wake: PendingWakeQueue::default(),
            queued_model_snapshots: VecDeque::new(),
            model_preferences:
                brain::session_store::preferences::WorkspaceStaffPreferences::default(),
            model_preferences_persisted:
                brain::session_store::preferences::WorkspaceStaffPreferences::default(),
            model_preferences_touched: std::collections::HashSet::new(),
            model_preferences_saving: None,
            model_preferences_pending_saves: VecDeque::new(),
            workspace_epoch: 0,
            prompt_cursor: None,
            generating: false,
            summarizing: false,
            active_turn_round: 0,
            turn_errors: HashMap::new(),
            active_turn_wish_id: None,
            active_explanation: None,
            turn_cancel: None,
            summary_cancel: None,
            streaming_reply: None,
            present_toast: None,
            highlighted_message: None,
            highlighted_nodes: HashMap::new(),
            pending_dispatch_after_load: Vec::new(),
            approval_agent_draft: HashMap::new(),
            approval_model_draft: HashMap::new(),
            approval_effort_draft: HashMap::new(),
            user_paused_workers: Default::default(),
            worker_event_runs: Default::default(),
            map_worker_runs: BTreeMap::new(),
            trace_view: None,
            map_worker_traces: BTreeMap::new(),
            map_worker_drawer_open: false,
            map_worker_input: None,
            worker_requests: BTreeMap::new(),
            slash: Default::default(),
        }
    }
}

impl WorkspaceStaffState {
    pub fn reset_for_workspace(&mut self, workspace_id: Option<String>) {
        if let Some(cancel) = self.turn_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(cancel) = self.summary_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // 已确认的写入携带原工作空间 ID，切换视图时继续按顺序落盘。
        let mut slash = std::mem::take(&mut self.slash);
        slash.reset_for_workspace();
        *self = Self {
            loaded_workspace_id: workspace_id,
            worker_requests: std::mem::take(&mut self.worker_requests),
            wish_input: self.wish_input.take(),

            wish_op_running: self.wish_op_running.take(),
            pending_wish_ops: std::mem::take(&mut self.pending_wish_ops),
            model_preferences_saving: self.model_preferences_saving.take(),
            model_preferences_pending_saves: std::mem::take(
                &mut self.model_preferences_pending_saves,
            ),
            workspace_epoch: self.workspace_epoch.wrapping_add(1),
            slash,
            ..Self::default()
        };
    }

    pub fn visible_worker_requests(&self) -> Option<&WorkerRequests> {
        self.worker_requests.get(self.loaded_workspace_id.as_ref()?)
    }

    pub fn visible_worker_requests_mut(&mut self) -> Option<&mut WorkerRequests> {
        self.worker_requests
            .get_mut(self.loaded_workspace_id.as_ref()?)
    }

    pub fn refresh_worker_waiting_status(&mut self) {
        use norma::protocol::MapWorkerStatus;
        let Some(ws) = self.loaded_workspace_id.as_ref() else {
            return;
        };
        let requests = self.worker_requests.get(ws);
        for run in self
            .map_worker_runs
            .values_mut()
            .filter(|r| r.status.is_active())
        {
            run.status = if requests
                .is_some_and(|r| r.permissions.iter().any(|p| p.map_id == run.map_id))
            {
                MapWorkerStatus::WaitingPermission
            } else if requests.is_some_and(|r| r.questions.iter().any(|q| q.map_id == run.map_id)) {
                MapWorkerStatus::WaitingQuestion
            } else {
                MapWorkerStatus::Running
            };
        }
    }

    pub fn focused_wish(&self) -> Option<&Wish> {
        if self.right_tab == StaffRightTab::Radar && self.focused_wish_id.is_none() {
            return None;
        }
        self.focused_wish_id
            .as_deref()
            .and_then(|id| {
                self.wishes
                    .iter()
                    .find(|w| w.id == id && w.status != WishStatus::Archived)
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
            })
    }

    pub fn focused_map(&self) -> Option<&KnowledgeMap> {
        let w = self.focused_wish()?;
        self.maps
            .get(w.map_id.as_ref()?)
            .filter(|m| m.wish_id == w.id)
    }

    pub fn selected_node<'a>(&self, map: &'a KnowledgeMap) -> Option<&'a MapNode> {
        let id = self.selected_node_id.as_deref()?;
        map.nodes.iter().find(|n| n.id == id)
    }

    pub fn active_workers_for_wish(&self, wish_id: &str) -> Vec<(String, String, u64)> {
        let Some(wish) = self.wishes.iter().find(|w| w.id == wish_id) else {
            return Vec::new();
        };
        let Some(map) = wish.map_id.as_deref().and_then(|id| self.maps.get(id)) else {
            return Vec::new();
        };
        map.nodes
            .iter()
            .filter(|n| matches!(n.status, NodeStatus::Running | NodeStatus::WaitingHitl))
            .filter_map(|n| {
                let (area_id, card_id) = n.card_ref.as_ref()?;
                let dispatch = n.dispatch_id.as_deref()?;
                Some((area_id.clone(), dispatch.to_owned(), *card_id))
            })
            .collect()
    }

    pub fn mark_nodes_highlighted(&mut self, map_id: &str, node_ids: &[String]) {
        let now = Instant::now();
        for id in node_ids {
            self.highlighted_nodes
                .insert((map_id.to_owned(), id.clone()), now);
        }
    }

    pub fn is_node_highlighted(&self, map_id: &str, node_id: &str) -> bool {
        self.highlighted_nodes
            .get(&(map_id.to_owned(), node_id.to_owned()))
            .is_some_and(|at| at.elapsed() < MAP_HIGHLIGHT_DURATION)
    }

    pub fn is_message_highlighted(&self, seq: u64) -> bool {
        self.highlighted_message
            .is_some_and(|(target, at)| target == seq && at.elapsed() < MSG_HIGHLIGHT_DURATION)
    }

    pub fn sync_list_count(&mut self) {
        let target = self.messages.len() + usize::from(self.streaming_reply.is_some());
        let current = self.list_state.item_count();
        if current == target {
            return;
        }
        if target > current {
            self.list_state.splice(current..current, target - current);
            // 用 ListOffset(item_ix = target) 贴底对齐，避免超长回复项被 scroll_to_reveal_item 顶对齐裁切底部决策卡按钮。
            self.list_state.scroll_to(gpui::ListOffset {
                item_ix: target,
                offset_in_item: gpui::px(0.),
            });
        } else {
            self.list_state.splice(target..current, 0);
        }
    }

    pub fn prepend_list_items(&mut self, added: usize) {
        if added > 0 {
            self.list_state.splice(0..0, added);
        }
    }

    pub fn remeasure_last_item(&mut self) {
        let count = self.list_state.item_count();
        if count > 0 {
            self.list_state.splice((count - 1)..count, 1);
            self.list_state.scroll_to(gpui::ListOffset {
                item_ix: count,
                offset_in_item: gpui::px(0.),
            });
        }
    }
}
