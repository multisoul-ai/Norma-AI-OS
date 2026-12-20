//! 分屏快捷创建卡片的纯交互状态机（零 GPUI 依赖）。

use canvas::{AgentProfile, NodeId, SplitDirection};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SplitCardKind {
    Terminal,
    Agent(AgentProfile),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SplitRequest {
    pub target: NodeId,
    pub direction: SplitDirection,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SplitAvailability {
    pub can_right: bool,
    pub can_down: bool,
}

impl SplitAvailability {
    pub fn allows(self, direction: SplitDirection) -> bool {
        match direction {
            SplitDirection::Right => self.can_right,
            SplitDirection::Down => self.can_down,
        }
    }

    pub fn alternate(self, direction: SplitDirection) -> Option<SplitDirection> {
        let other = match direction {
            SplitDirection::Right => SplitDirection::Down,
            SplitDirection::Down => SplitDirection::Right,
        };
        self.allows(other).then_some(other)
    }

    pub fn any(self) -> bool {
        self.can_right || self.can_down
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PendingSplitMode {
    Split {
        target: NodeId,
        direction: SplitDirection,
        availability: SplitAvailability,
    },
    FirstCard,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingSplitSession {
    pub mode: PendingSplitMode,
    pub query: String,
    pub selected_index: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SplitRejection {
    SelectCardFirst,
    TooSmall,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SplitFlowOutcome {
    Opened,
    DirectionSwitched(SplitDirection),
    QueryUpdated,
    SelectionMoved,
    Confirm {
        kind: SplitCardKind,
        split: Option<SplitRequest>,
    },
    Cancelled,
    Rejected(SplitRejection),
    BlockedBySize {
        alternate: Option<SplitDirection>,
    },
    Ignored,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SplitFlowState {
    active: Option<PendingSplitSession>,
    last_kind: Option<SplitCardKind>,
}

impl SplitCardKind {
    /// 与 `⌘1…⌘9` 保持单一真值顺序，无数字快捷键的智能体排在后面。
    pub fn ordered_catalog() -> Vec<Self> {
        vec![
            Self::Terminal,
            Self::Agent(AgentProfile::Claude),
            Self::Agent(AgentProfile::Codex),
            Self::Agent(AgentProfile::Cursor),
            Self::Agent(AgentProfile::OpenCode),
            Self::Agent(AgentProfile::Grok),
            Self::Agent(AgentProfile::Kimi),
            Self::Agent(AgentProfile::Pi),
            Self::Agent(AgentProfile::Hermes),
            Self::Agent(AgentProfile::ZCode),
            Self::Agent(AgentProfile::InfCode),
            Self::Agent(AgentProfile::Antigravity),
        ]
    }

    pub fn digit_slot(self) -> Option<u8> {
        match self {
            Self::Terminal => Some(1),
            Self::Agent(AgentProfile::Claude) => Some(2),
            Self::Agent(AgentProfile::Codex) => Some(3),
            Self::Agent(AgentProfile::Cursor) => Some(4),
            Self::Agent(AgentProfile::OpenCode) => Some(5),
            Self::Agent(AgentProfile::Grok) => Some(6),
            Self::Agent(AgentProfile::Kimi) => Some(7),
            Self::Agent(AgentProfile::Pi) => Some(8),
            Self::Agent(AgentProfile::Hermes) => Some(9),
            Self::Agent(
                AgentProfile::ZCode | AgentProfile::InfCode | AgentProfile::Antigravity,
            ) => None,
        }
    }

    pub fn from_digit(slot: u8) -> Option<Self> {
        match slot {
            1 => Some(Self::Terminal),
            2 => Some(Self::Agent(AgentProfile::Claude)),
            3 => Some(Self::Agent(AgentProfile::Codex)),
            4 => Some(Self::Agent(AgentProfile::Cursor)),
            5 => Some(Self::Agent(AgentProfile::OpenCode)),
            6 => Some(Self::Agent(AgentProfile::Grok)),
            7 => Some(Self::Agent(AgentProfile::Kimi)),
            8 => Some(Self::Agent(AgentProfile::Pi)),
            9 => Some(Self::Agent(AgentProfile::Hermes)),
            _ => None,
        }
    }

    pub fn search_tokens(self) -> &'static [&'static str] {
        match self {
            Self::Terminal => &["terminal", "term", "zsh", "shell", "终端"],
            Self::Agent(AgentProfile::Claude) => &["claude", "claude code"],
            Self::Agent(AgentProfile::Codex) => &["codex"],
            Self::Agent(AgentProfile::Cursor) => &["cursor", "cursor agent"],
            Self::Agent(AgentProfile::OpenCode) => &["opencode", "open code"],
            Self::Agent(AgentProfile::Grok) => &["grok", "grok build"],
            Self::Agent(AgentProfile::Kimi) => &["kimi", "kimi code"],
            Self::Agent(AgentProfile::Pi) => &["pi"],
            Self::Agent(AgentProfile::Hermes) => &["hermes"],
            Self::Agent(AgentProfile::ZCode) => &["zcode", "z code"],
            Self::Agent(AgentProfile::InfCode) => &["infcode", "inf code"],
            Self::Agent(AgentProfile::Antigravity) => &["antigravity", "agy"],
        }
    }

    fn matches_query(self, query: &str) -> bool {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return true;
        }
        self.search_tokens()
            .iter()
            .any(|token| token.to_ascii_lowercase().contains(&needle))
    }
}

impl SplitFlowState {
    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }

    pub fn session(&self) -> Option<&PendingSplitSession> {
        self.active.as_ref()
    }

    pub fn last_kind(&self) -> SplitCardKind {
        self.last_kind.unwrap_or(SplitCardKind::Terminal)
    }

    pub fn filtered_items(&self) -> Vec<SplitCardKind> {
        let query = self
            .active
            .as_ref()
            .map(|session| session.query.as_str())
            .unwrap_or("");
        SplitCardKind::ordered_catalog()
            .into_iter()
            .filter(|kind| kind.matches_query(query))
            .collect()
    }

    pub fn highlighted_kind(&self) -> Option<SplitCardKind> {
        let session = self.active.as_ref()?;
        let items = self.filtered_items();
        items.get(session.selected_index).copied()
    }

    pub fn trigger_direction(
        &mut self,
        direction: SplitDirection,
        target: Option<NodeId>,
        visible_card_count: usize,
        availability: SplitAvailability,
    ) -> SplitFlowOutcome {
        if let Some(session) = self.active.as_mut() {
            match &mut session.mode {
                PendingSplitMode::Split {
                    direction: current, ..
                } if *current != direction => {
                    *current = direction;
                    return SplitFlowOutcome::DirectionSwitched(direction);
                }
                PendingSplitMode::Split { .. } | PendingSplitMode::FirstCard => {
                    return self.confirm_selected();
                }
            }
        }

        let mode = if visible_card_count == 0 {
            PendingSplitMode::FirstCard
        } else if let Some(target) = target {
            if !availability.any() {
                return SplitFlowOutcome::Rejected(SplitRejection::TooSmall);
            }
            PendingSplitMode::Split {
                target,
                direction,
                availability,
            }
        } else {
            return SplitFlowOutcome::Rejected(SplitRejection::SelectCardFirst);
        };

        let default_kind = self.last_kind();
        let selected_index = SplitCardKind::ordered_catalog()
            .iter()
            .position(|kind| *kind == default_kind)
            .unwrap_or(0);
        self.active = Some(PendingSplitSession {
            mode,
            query: String::new(),
            selected_index,
        });
        SplitFlowOutcome::Opened
    }

    pub fn confirm_kind(&mut self, kind: SplitCardKind) -> SplitFlowOutcome {
        let Some(session) = self.active.as_ref() else {
            return SplitFlowOutcome::Ignored;
        };
        let split = match session.mode {
            PendingSplitMode::Split {
                target,
                direction,
                availability,
            } => {
                if !availability.allows(direction) {
                    return SplitFlowOutcome::BlockedBySize {
                        alternate: availability.alternate(direction),
                    };
                }
                Some(SplitRequest { target, direction })
            }
            PendingSplitMode::FirstCard => None,
        };
        self.active = None;
        self.last_kind = Some(kind);
        SplitFlowOutcome::Confirm { kind, split }
    }

    pub fn select_digit(&mut self, slot: u8) -> SplitFlowOutcome {
        if !self.is_open() {
            return SplitFlowOutcome::Ignored;
        }
        let Some(kind) = SplitCardKind::from_digit(slot) else {
            return SplitFlowOutcome::Ignored;
        };
        self.confirm_kind(kind)
    }

    pub fn confirm_selected(&mut self) -> SplitFlowOutcome {
        let Some(kind) = self.highlighted_kind() else {
            return SplitFlowOutcome::Ignored;
        };
        self.confirm_kind(kind)
    }

    pub fn push_query_char(&mut self, ch: char) -> SplitFlowOutcome {
        let Some(session) = self.active.as_mut() else {
            return SplitFlowOutcome::Ignored;
        };
        session.query.push(ch);
        session.selected_index = 0;
        SplitFlowOutcome::QueryUpdated
    }

    pub fn pop_query_char(&mut self) -> SplitFlowOutcome {
        let Some(session) = self.active.as_mut() else {
            return SplitFlowOutcome::Ignored;
        };
        if session.query.pop().is_none() {
            return SplitFlowOutcome::Ignored;
        }
        session.selected_index = 0;
        SplitFlowOutcome::QueryUpdated
    }

    pub fn move_selection(&mut self, delta: isize) -> SplitFlowOutcome {
        let items_len = self.filtered_items().len();
        let Some(session) = self.active.as_mut() else {
            return SplitFlowOutcome::Ignored;
        };
        if items_len == 0 {
            return SplitFlowOutcome::Ignored;
        }
        let len = items_len as isize;
        let next = (session.selected_index as isize + delta).rem_euclid(len) as usize;
        session.selected_index = next;
        SplitFlowOutcome::SelectionMoved
    }

    pub fn cancel(&mut self) -> SplitFlowOutcome {
        if self.active.take().is_some() {
            SplitFlowOutcome::Cancelled
        } else {
            SplitFlowOutcome::Ignored
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/split_flow_tests.rs"]
mod tests;
