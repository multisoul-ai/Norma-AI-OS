use canvas::AgentProfile;
use runtime::command::{CommandSuggestion, DockCommand};
use ui::icons::ToolbarIcon;

pub(super) fn dock_item_icon(item: &CommandSuggestion) -> ToolbarIcon {
    match &item.command {
        Some(DockCommand::Agent(profile)) => agent_icon(*profile),
        Some(DockCommand::Terminal) => ToolbarIcon::Terminal,
        Some(DockCommand::Browser) => ToolbarIcon::Browser,
        Some(DockCommand::Preview | DockCommand::Help) => ToolbarIcon::Preview,
        Some(DockCommand::Theme(_)) => ToolbarIcon::Settings,
        Some(DockCommand::AddProject(_) | DockCommand::BrowseProject) => ToolbarIcon::Workspaces,
        None if item.completion.starts_with("/theme") => ToolbarIcon::Settings,
        None => ToolbarIcon::Plus,
    }
}

pub(crate) fn agent_icon(profile: AgentProfile) -> ToolbarIcon {
    match profile {
        AgentProfile::Codex => ToolbarIcon::Codex,
        AgentProfile::Claude => ToolbarIcon::Claude,
        AgentProfile::OpenCode => ToolbarIcon::OpenCode,
        AgentProfile::InfCode => ToolbarIcon::InfCode,
        AgentProfile::Cursor => ToolbarIcon::Cursor,
        AgentProfile::Grok => ToolbarIcon::Grok,
        AgentProfile::Kimi => ToolbarIcon::Kimi,
        AgentProfile::ZCode => ToolbarIcon::ZCode,
        AgentProfile::Pi => ToolbarIcon::Pi,
        AgentProfile::Hermes => ToolbarIcon::Hermes,
        AgentProfile::Antigravity => ToolbarIcon::Antigravity,
    }
}
