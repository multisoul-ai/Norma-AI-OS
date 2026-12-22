//! 幕僚斜杠技能菜单、选中技能胶囊及 `/clear` 会话清空状态定义。

use brain::session_store::preferences::WorkspaceStaffPreferences;
use brain::skills::{DiscoveredSkill, SkillScope};
use gpui::ScrollHandle;
use norma::protocol::MessageIntent;
use std::collections::VecDeque;
use std::ops::Range;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Clone, Debug)]
pub(crate) struct ClearConversationConfirm {
    pub message_count: usize,
    pub had_running_turn: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SelectedStaffSkill {
    pub name: String,
    pub description: String,
    pub skill_dir: PathBuf,
    pub skill_file: PathBuf,
    pub scope_label: String,
}

impl SelectedStaffSkill {
    pub(crate) fn from_discovered(skill: &DiscoveredSkill, global_label: &str) -> Self {
        let scope_label = match &skill.scope {
            SkillScope::Project { project_name, .. } => project_name.clone(),
            SkillScope::Global => global_label.to_owned(),
        };
        Self {
            name: skill.name.clone(),
            description: skill.description.clone(),
            skill_dir: skill.skill_dir.clone(),
            skill_file: skill.skill_file.clone(),
            scope_label,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PendingAfterClearMessage {
    pub text: String,
    pub intent: Option<MessageIntent>,
    pub area_id: Option<String>,
    pub prefs_override: Option<WorkspaceStaffPreferences>,
}

#[derive(Default)]
pub(crate) struct StaffSlashMenuState {
    pub open: bool,
    pub query: String,
    pub replace_range: Range<usize>,
    pub highlighted: Option<usize>,
    pub dismissed_text: Option<String>,
    pub scroll: ScrollHandle,
    pub skills: Vec<DiscoveredSkill>,
    pub skills_loading: bool,
    pub skills_loaded_at: Option<Instant>,
    pub skills_epoch: u64,
}

impl StaffSlashMenuState {
    pub(crate) fn close_immediate(&mut self) {
        self.open = false;
        self.query.clear();
        self.replace_range = 0..0;
        self.highlighted = None;
    }
}

#[derive(Default)]
pub(crate) struct StaffSlashState {
    pub conversation_epoch: u64,
    pub clearing_conversation: bool,
    pub pending_after_clear: VecDeque<PendingAfterClearMessage>,
    pub active_staff_token: Option<String>,
    pub clear_conversation_confirm: Option<ClearConversationConfirm>,
    pub selected_skill: Option<SelectedStaffSkill>,
    pub menu: StaffSlashMenuState,
}

impl StaffSlashState {
    pub(crate) fn reset_for_workspace(&mut self) {
        self.conversation_epoch = self.conversation_epoch.wrapping_add(1);
        self.clearing_conversation = false;
        self.pending_after_clear.clear();
        self.active_staff_token = None;
        self.clear_conversation_confirm = None;
        self.selected_skill = None;
        let next_skills_epoch = self.menu.skills_epoch.wrapping_add(1);
        self.menu = StaffSlashMenuState {
            skills_epoch: next_skills_epoch,
            ..Default::default()
        };
    }
}
