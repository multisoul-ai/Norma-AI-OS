//! Staff UI state is a cache; TaskStore is the authoritative writer.
use super::MultisoulApp;
use gpui::{Context, Entity};
use norma::protocol::{Task, WorkerPhase};
use std::collections::BTreeMap;
use std::time::Instant;
use ui::component::input::{InputState, TextareaState};
mod actions;
mod archive;
mod catalog;
mod delivery;
#[cfg(test)]
pub(crate) use delivery::{emits_ready_signal, AGENT_OUTPUT_QUIET, AGENT_STARTUP_GRACE};
pub(crate) use delivery::{output_is_quiet, quiet_allows_typing, startup_can_type};
mod activity;
mod appearance;
mod clear_modal;
mod composer;
mod composer_model_picker;
mod decision_card;
mod decisions_panel;
mod detail;
mod images;
mod knowledge_map_actions;
mod knowledge_map_canvas;
mod knowledge_map_detail;
mod knowledge_map_expanded;
mod knowledge_map_layout;
mod knowledge_map_nodes;
mod knowledge_map_paint;
mod knowledge_map_sections;
mod knowledge_map_view;
mod legacy_archive;
mod map_worker_autonomy;
mod map_worker_bar;
mod map_worker_cards;
mod map_worker_copy;
mod map_worker_pickers;
mod messages;
mod modals;
pub(crate) mod model_settings;
mod open_link;
mod trace_list;
pub(crate) use open_link::{handle_link_click, register_link_target};
mod delivery_summary;
mod drafts;
mod follow_up;
mod list_type;
mod matters;
mod node_chat;
mod plan_editor;
mod proposal_choice;
mod pulse_bar;
mod questions;
mod radar_metrics;
mod radar_panel;
mod review_help;
mod right_pane;
pub(crate) mod slash_menu;
mod task_list;
mod task_row;
mod task_time;
mod toast;
mod view;
mod wish_controls;
mod wish_delete_modal;
mod wish_list;
mod wish_menu;
mod wish_row;
mod wish_state;
mod worker_questions;
mod worker_remove;
mod workspace;
mod workspace_chat;
mod workspace_chat_items;
mod workspace_composer;
mod workspace_decision_cards;
mod workspace_proposal_card;
pub(crate) mod workspace_state;

/// 与原型相同：窄桌面压缩列表，保留对话宽度。
pub(crate) fn sidebar_width(window: &gpui::Window) -> f32 {
    let width = f32::from(window.viewport_size().width);
    if width < 760.0 {
        0.0
    } else {
        280.0
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct StaffImageDraftKey {
    pub workspace: String,
    pub task: String,
}

#[derive(Default)]
pub(crate) struct StaffState {
    pub(super) matters: matters::MatterViews,
    pub enabled: bool,
    pub fullscreen: bool,
    pub sidebar_open: bool,
    pub loaded: bool,
    pub loading: bool,
    pub busy: bool,
    pub tasks: BTreeMap<String, Task>,
    pub activity: BTreeMap<String, activity::TaskActivity>,
    pub mirroring_questions: bool,
    pub worker_answers: Vec<(
        norma::protocol::QuestionRef,
        Vec<norma::protocol::QuestionAnswer>,
    )>,
    pub question_subscriptions: BTreeMap<String, Vec<gpui::Subscription>>,
    pub question_editors: BTreeMap<String, crate::workspace::desktop::QuestionEditor>,
    pub expanded: std::collections::BTreeSet<String>,
    pub workspace_id: Option<String>,
    pub project_filter: Option<String>,
    pub target_project: Option<String>,
    pub task_projects: BTreeMap<String, (String, String)>,
    pub selected: Option<String>,
    pub drafts: BTreeMap<String, String>,
    pub images: Vec<String>,
    pub images_key: Option<StaffImageDraftKey>,
    pub image_drafts: BTreeMap<StaffImageDraftKey, Vec<String>>,
    pub image_uploads: BTreeMap<String, u8>,
    pub discarded_image_workspaces: std::collections::HashSet<String>,
    /// 采纳前用户为提案改选的智能体类型；缺省沿用提案原值。
    pub proposal_agents: BTreeMap<(String, u64), String>,
    /// 采纳前选定的模型 id；缺省表示用 CLI 默认。
    pub proposal_models: BTreeMap<(String, u64), String>,
    /// 已为模型下拉触发过后端模型列表读取。
    pub models_probed: bool,
    pub input: Option<Entity<TextareaState>>,
    pub search: Option<Entity<InputState>>,
    pub query: String,
    pub filter: Option<norma::protocol::TaskDisplayStatus>,
    pub archive_view: bool,
    pub toast: Option<StaffToast>,
    pub remove_ask: Option<WorkerRemoveAsk>,
    pub toast_generation: u64,
    pub scroll: gpui::ScrollHandle,
    /// 贴底跟随中：内容之后变高（表格换行、流式文字转 Markdown）时补滚到底；用户上翻即退出。
    pub pinned: bool,
    pub error: Option<ui::i18n::LocalizedText>,
    /// 正在往卡片里投 prompt 的计时。阶段以 `phase` 为准，任务快照回来时盖回去。
    pub clocks: BTreeMap<u64, DeliveryClock>,
    /// 已过 15 秒未确认窗口、仍在等待晚到运行确认或真实完成的卡片节点（O(1) 避免热路径重复同步）。
    pub unconfirmed_nodes: std::collections::HashSet<u64>,
    pub events: std::cell::RefCell<std::collections::VecDeque<brain::BrainEvent>>,
    pub saving_event: bool,
    pub recorded: std::cell::RefCell<
        std::collections::VecDeque<(brain::BrainEvent, brain::staff::TaskEventResult)>,
    >,
    /// 工作空间级常驻幕僚单会话（愿望、知识地图、分页对话与永久决策账本）状态。
    pub ws: workspace_state::WorkspaceStaffState,
    /// 输入栏底部模型与推理强度上弹菜单状态。
    pub model_picker: composer_model_picker::state::ComposerModelPickerState,
}

#[derive(Clone)]
pub(crate) struct StaffToast {
    pub text: ui::i18n::LocalizedText,
    pub undo_task: Option<String>,
    /// 提示条上「撤销」恢复的 Worker：(任务号, dispatch_id)。
    pub undo_worker: Option<(String, String)>,
    /// 提示条上「恢复」还原的愿望 ID。
    pub undo_wish: Option<String>,
    pub generation: u64,
}

/// 用户点了移除，但 Worker 还在执行：等确认。
#[derive(Clone)]
pub(crate) struct WorkerRemoveAsk {
    pub task_id: String,
    pub dispatch_id: String,
    pub agent: String,
}

#[derive(Clone)]
pub(crate) struct DeliveryClock {
    pub dispatch: String,
    pub prompt: String,
    pub since: Instant,
    pub grace_spent: bool,
    pub saw_ready_before_type: bool,
    pub phase: WorkerPhase,
}

impl MultisoulApp {
    pub(crate) fn staff_owns_right_pane(&self) -> bool {
        self.staff.enabled && self.staff.ws.right_mode == workspace_state::StaffRightPaneMode::Staff
    }

    /// 切换幕僚右栏与内容抽屉互斥模式；离开内容抽屉时同步隐藏原生 `WKWebView` 防止覆盖知识地图（D11）。
    pub(crate) fn switch_staff_right_mode(
        &mut self,
        mode: workspace_state::StaffRightPaneMode,
        cx: &mut Context<Self>,
    ) {
        if self.staff.ws.right_mode == workspace_state::StaffRightPaneMode::ContentDrawer
            && mode == workspace_state::StaffRightPaneMode::Staff
        {
            self.hide_desktop_content_browsers();
        }
        self.staff.ws.right_mode = mode;
        cx.notify();
    }

    pub(crate) fn receive_staff_tasks(&mut self, tasks: Vec<Task>, cx: &mut Context<Self>) {
        for task in tasks {
            if self
                .staff
                .tasks
                .get(&task.id)
                .is_none_or(|old| old.revision <= task.revision)
            {
                if self.staff.selected.as_deref() == Some(&task.id) {
                    let previous = self
                        .staff
                        .tasks
                        .get(&task.id)
                        .map_or(0, |old| old.messages.len());
                    // 贴底跟随：只有原本就在底部附近、或用户刚发了消息时才自动滚动。
                    if task.messages.len() > previous
                        && (self.staff_near_bottom()
                            || matches!(
                                task.messages.last(),
                                Some(norma::protocol::TaskMessage::User { .. })
                            ))
                    {
                        self.staff.pinned = true;
                        self.staff.scroll.scroll_to_bottom();
                    }
                }
                for question in &task.questions {
                    if question.state != norma::protocol::StaffQuestionState::Pending {
                        self.staff.question_editors.remove(&question.id);
                        self.staff.question_subscriptions.remove(&question.id);
                    }
                }
                self.staff.tasks.insert(task.id.clone(), task);
            }
        }
        self.overlay_delivery_clocks();
        self.staff.loaded = true;
        self.notify_staff(cx);
    }

    /// 流式增量：只替换本轮那条回复，不碰 revision；落盘后的完整任务会覆盖它。
    pub(crate) fn receive_staff_reply(
        &mut self,
        task_id: &str,
        index: usize,
        reply: norma::protocol::StaffReply,
        cx: &mut Context<Self>,
    ) {
        let Some(slot) = self
            .staff
            .tasks
            .get_mut(task_id)
            .and_then(|task| task.messages.get_mut(index))
        else {
            return;
        };
        let norma::protocol::TaskMessage::Staff(old) = slot else {
            return;
        };
        *old = reply;
        // 只看 pinned，不看 near_bottom。上翻 30px 仍在 48px 内，下一块不能把视图拽回去。
        if self.staff.selected.as_deref() == Some(task_id) && self.staff.pinned {
            self.staff.scroll.scroll_to_bottom();
        }
        self.notify_staff(cx);
    }

    /// 与桌面助手对话相同的 48px 贴底阈值。
    pub(crate) fn staff_near_bottom(&self) -> bool {
        f32::from(self.staff.scroll.max_offset().y) + f32::from(self.staff.scroll.offset().y)
            <= 48.0
    }

    /// 滚轮监听发生在 GPUI 改偏移之前。上翻退出跟随；下翻用这一笔之后的位置决定是否恢复。
    pub(crate) fn staff_note_scroll_wheel(&mut self, delta_y: gpui::Pixels) {
        if delta_y > gpui::px(0.) {
            self.staff.pinned = false;
        } else if delta_y < gpui::px(0.) {
            let max_h = self.staff.scroll.max_offset().y;
            let next = (self.staff.scroll.offset().y + delta_y).clamp(-max_h, gpui::px(0.));
            if f32::from(max_h) + f32::from(next) <= 48.0 {
                self.staff.pinned = true;
            }
        }
    }

    pub(crate) fn notify_staff(&self, cx: &mut Context<Self>) {
        cx.notify();
        if let Some(host) = self.desktop_host.clone() {
            cx.defer(move |cx| {
                let _ = host.update(cx, |_, cx| cx.notify());
            });
        }
    }
}

pub(crate) fn error_message(reason: String) -> ui::i18n::LocalizedText {
    known_error_message(&reason).unwrap_or_else(|| {
        tracing::warn!(%reason, "staff operation failed");
        ui::i18n::message("staff.operation_failed", &[])
    })
}

pub(super) fn known_error_message(reason: &str) -> Option<ui::i18n::LocalizedText> {
    let (code, detail) = reason.split_once('\n').unwrap_or((reason, ""));
    let key = match code {
        "staff.proposal_superseded" => "staff.proposal_superseded",
        "staff.question_invalid" | "incomplete_answers" | "invalid_answer_cardinality" => {
            "staff.question_invalid"
        }
        "staff.question_unavailable" => "staff.question_unavailable",
        "staff.question_identity_changed" => "staff.question_identity_changed",
        "staff.invalid_source" => "staff.invalid_source",
        "staff.denied.decide" => "staff.denied.decide",
        "staff.denied.answer" => "staff.denied.answer",
        "staff.denied.legacy_assign" => "staff.denied.legacy_assign",
        "staff.denied.task_scope" => "staff.denied.task_scope",
        "staff.denied.reply" => "staff.denied.reply",
        "staff.denied.user_message" => "staff.denied.user_message",
        "staff.denied.adopt" => "staff.denied.adopt",
        "staff.denied.remove_worker" => "staff.denied.remove_worker",
        "staff.denied.unarchive" => "staff.denied.unarchive",
        "staff.denied.archive_not_done" => "staff.denied.archive_not_done",
        "staff.denied.other_task" => "staff.denied.other_task",
        "staff.denied.history_scope" => "staff.denied.history_scope",
        "staff.denied.report_rate" => "staff.denied.report_rate",
        "staff.denied.session_permanent" => "staff.denied.session_permanent",
        "staff.denied.other_workspace" => "staff.denied.other_workspace",
        "staff.denied.inactive_turn" => "staff.denied.inactive_turn",
        "staff.denied.wish_me_mutation" => "staff.denied.wish_me_mutation",
        "staff.denied.map_me_mutation" => "staff.denied.map_me_mutation",
        "staff.denied.map_hitl_resolve" => "staff.denied.map_hitl_resolve",
        "staff.denied.map_exclude" => "staff.denied.map_exclude",
        "staff.denied.map_running_worker_override" => "staff.denied.map_running_worker_override",
        "map.pending_question_blocks_complete" => "map.pending_question_blocks_complete",
        "map.conflict_revision" => "map.conflict_revision",
        "map.cycle_detected" => "map.cycle_detected",
        "map.invalid_area" => "map.invalid_area",
        "map.not_dispatchable" => "map.not_dispatchable",
        "map.not_found" => "map.not_found",
        "staff.agent_unavailable" => "staff.agent_unavailable",
        "staff.owner_unresolved" => "staff.owner_unresolved",
        "staff.owner_assignment_not_requested" => "staff.owner_assignment_not_requested",
        "staff.worker_card_gone" => "staff.worker_card_gone",
        "staff.proposal_unavailable" => "staff.proposal_unavailable",
        "staff.approval_required" => "staff.approval_required",
        "staff.worker_not_ready" | "staff.worker_needs_attention" => "staff.worker_needs_attention",
        "staff.map_worker.once_only" => "staff.map_worker.once_only",
        "staff.map_worker.needs_check" => "staff.map_worker.needs_check",
        "staff.map_worker.request_timeout" => "staff.map_worker.request_timeout",
        "staff.map_worker.request_disconnected" => "staff.map_worker.request_disconnected",
        "staff.map_worker.pending_check" => "staff.map_worker.pending_check",
        "staff.map_worker.restart_required" => "staff.map_worker.restart_required",
        "staff.map_worker.quality_limit" => "staff.map_worker.quality_limit",
        "staff.map_worker.schedule_stalled" => "staff.map_worker.schedule_stalled",
        "staff.map_worker.unsupported_host" => "staff.map_worker.unsupported_host",
        "staff.map_worker.host_blocked" => "staff.map_worker.host_blocked",
        "staff.map_worker.evidence_missing" => "staff.map_worker.evidence_missing",
        "map.host_managed" | "map.stale_attempt" => "staff.map_worker.managed",
        "staff.map_worker.request_declined" => "staff.map_worker.request_declined",
        "staff.worker_failed" => "staff.worker_failed",
        "staff.worker_cancelled" => "staff.worker_cancelled",
        "staff.connection_unavailable" => "staff.connection_unavailable",
        "invalid_image" => "staff.image_invalid",
        "too_many_images" => "staff.image_too_many",
        "image_storage_full" => "staff.image_storage_full",
        "image_storage_unavailable" => "staff.image_unavailable",
        "island.staff_loading" => "island.staff_loading",
        "island.staff_disabled" => "island.staff_disabled",
        "island.staff_no_workspace" => "island.staff_no_workspace",
        "staff.map_worker.interrupted_on_restart" => "staff.map_worker.interrupted_on_restart",
        "staff.map_worker.pause_hitl" => "staff.map_worker.pause_hitl",
        "staff.map_worker.pause_user" => "staff.map_worker.pause_user",
        "staff.map_worker.pause_stalled_no_progress" => {
            "staff.map_worker.pause_stalled_no_progress"
        }
        "staff.map_worker.pause_review" => "staff.map_worker.pause_review",
        "staff.map_worker.map_load_failed" => "staff.map_worker.map_load_failed",
        "staff.map_worker.pause_unapproved" => "staff.map_worker.pause_unapproved",
        "staff.map_worker.pause_node_failed" => "staff.map_worker.pause_node_failed",
        "staff.map_worker.remote_cancelled" => "staff.map_worker.remote_cancelled",
        _ => return None,
    };
    if key == "staff.agent_unavailable" && !detail.is_empty() {
        return Some(ui::i18n::message(
            "staff.agent_unavailable_choices",
            &[("engines", detail.to_owned())],
        ));
    }
    let msg = ui::i18n::message(key, &[]);
    if !detail.is_empty() {
        return Some(format!("{msg}\n{detail}").into());
    }
    Some(msg)
}

#[cfg(test)]
pub(crate) static STAFF_BRAIN_DIR_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
#[path = "../../tests/unit/staff_task_time_tests.rs"]
mod task_time_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_layout_tests.rs"]
mod layout_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_layout_wrap_tests.rs"]
mod layout_wrap_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_worker_delivery_tests.rs"]
mod delivery_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_card_tests.rs"]
mod card_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_keyboard_tests.rs"]
mod keyboard_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_content_layout_tests.rs"]
mod content_layout_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_rich_reply_tests.rs"]
mod rich_reply_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_reply_tests.rs"]
mod reply_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_timeline_flow_tests.rs"]
mod timeline_flow_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_wide_column_tests.rs"]
mod wide_column_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_theme_adaptation_tests.rs"]
mod theme_adaptation_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_knowledge_map_ui_tests.rs"]
mod knowledge_map_ui_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_wish_lifecycle_ui_tests.rs"]
mod wish_lifecycle_ui_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_composer_model_picker_tests.rs"]
mod composer_model_picker_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_composer_model_picker_layout_tests.rs"]
mod composer_model_picker_layout_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_composer_model_picker_interaction_tests.rs"]
mod composer_model_picker_interaction_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_wish_guard_tests.rs"]
mod wish_guard_tests;

#[cfg(test)]
#[path = "../../tests/unit/staff_skills_clear_tests.rs"]
mod skills_clear_tests;
