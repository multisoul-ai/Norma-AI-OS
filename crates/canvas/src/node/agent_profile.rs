use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum AgentProfile {
    Claude,
    Codex,
    Cursor,
    Grok,
    OpenCode,
    InfCode,
    Kimi,
    ZCode,
    Pi,
    Hermes,
    Antigravity,
}

impl AgentProfile {
    pub fn display_title(self) -> &'static str {
        match self {
            AgentProfile::Claude => "Claude",
            AgentProfile::Codex => "Codex",
            AgentProfile::Cursor => "Cursor",
            AgentProfile::Grok => "Grok",
            AgentProfile::OpenCode => "OpenCode",
            AgentProfile::InfCode => "InfCode",
            AgentProfile::Kimi => "Kimi",
            AgentProfile::ZCode => "ZCode",
            AgentProfile::Pi => "Pi",
            AgentProfile::Hermes => "Hermes",
            AgentProfile::Antigravity => "Antigravity",
        }
    }
}
