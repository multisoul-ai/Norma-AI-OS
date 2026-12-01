use super::{AgentProfileValue, PreviewTypeValue};
use crate::protocol::{AgentProfile, PreviewType};

impl From<AgentProfileValue> for AgentProfile {
    fn from(value: AgentProfileValue) -> Self {
        match value {
            AgentProfileValue::Claude => AgentProfile::Claude,
            AgentProfileValue::Codex => AgentProfile::Codex,
            AgentProfileValue::Cursor => AgentProfile::Cursor,
            AgentProfileValue::Grok => AgentProfile::Grok,
            AgentProfileValue::OpenCode => AgentProfile::OpenCode,
            AgentProfileValue::InfCode => AgentProfile::InfCode,
            AgentProfileValue::Kimi => AgentProfile::Kimi,
            AgentProfileValue::ZCode => AgentProfile::ZCode,
            AgentProfileValue::Pi => AgentProfile::Pi,
            AgentProfileValue::Hermes => AgentProfile::Hermes,
            AgentProfileValue::Antigravity => AgentProfile::Antigravity,
        }
    }
}

impl From<PreviewTypeValue> for PreviewType {
    fn from(value: PreviewTypeValue) -> Self {
        match value {
            PreviewTypeValue::Markdown => PreviewType::Markdown,
            PreviewTypeValue::Text => PreviewType::Text,
            PreviewTypeValue::Image => PreviewType::Image,
        }
    }
}
