//! App command shortcut registry, preferences, and validation.

use gpui::Keystroke;
use serde::{Deserialize, Serialize};
use std::fmt;
use storage::SettingsStore;

mod catalog;
pub(crate) mod idea_assign;
pub(crate) use catalog::{default_shortcut_entries, read_only_behaviors};

const SHORTCUT_PREFS_KEY: &str = "keyboard.shortcuts.v1";

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ShortcutCommandId {
    FocusCommandInput,
    NewWindow,
    NewWorkspace,
    AddProject,
    SwitchWorkspace,
    PreviousWorkspace,
    NextWorkspace,
    PreviousProject,
    NextProject,
    ExpandSelectedProject,
    ShowProjectOverview,
    ShowWorkspaceDirectory,
    NewTerminal,
    NewBrowser,
    OpenFileWorkbench,
    ShowChanges,
    CopyCardContent,
    OpenProject,
    OpenPreviewFile,
    SavePreviewFile,
    NewClaudeAgent,
    NewCodexAgent,
    NewCursorAgent,
    NewGrokAgent,
    NewOpenCodeAgent,
    NewInfCodeAgent,
    NewKimiAgent,
    NewZCodeAgent,
    NewPiAgent,
    NewHermesAgent,
    NewAntigravityAgent,
    DeleteCard,
    SplitRight,
    SplitDown,
    ReflowLayout,
    ToggleMasterLayout,
    ExitFocus,
    ToggleSettings,
    /// `⌘⇧B`：弹出或关闭大脑活动窗口。
    ToggleBrainTrace,
    /// 系统级全局热键：任何 App 在前台时展开或收起灵动岛（Carbon 注册，见 `island::hotkey`）。
    ToggleIsland,
    VoiceInteraction,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct ShortcutPreferences {
    #[serde(default, deserialize_with = "lenient_overrides")]
    overrides: Vec<ShortcutOverride>,
}

/// Overrides for commands removed in later versions are dropped instead of failing the whole list.
fn lenient_overrides<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<ShortcutOverride>, D::Error> {
    let raw = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect())
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct ShortcutOverride {
    command: ShortcutCommandId,
    keystroke: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ShortcutEntry {
    pub(crate) command: ShortcutCommandId,
    pub(crate) category: &'static str,
    pub(crate) title: &'static str,
    pub(crate) hint: &'static str,
    pub(crate) default_keystroke: Option<&'static str>,
    pub(crate) editable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct EffectiveShortcutEntry {
    pub(crate) command: ShortcutCommandId,
    pub(crate) category: &'static str,
    pub(crate) title: &'static str,
    pub(crate) hint: &'static str,
    pub(crate) default_keystroke: Option<&'static str>,
    pub(crate) current_keystroke: Option<String>,
    pub(crate) editable: bool,
    pub(crate) modified: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ReadOnlyShortcutBehavior {
    pub(crate) title: &'static str,
    pub(crate) hint: &'static str,
    pub(crate) keystroke: &'static str,
    pub(crate) scope: &'static str,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ShortcutStatus {
    pub(crate) message: Option<ui::i18n::LocalizedText>,
    pub(crate) is_error: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ShortcutSettingsState {
    pub(crate) prefs: ShortcutPreferences,
    pub(crate) effective: Vec<EffectiveShortcutEntry>,
    pub(crate) recording: Option<ShortcutCommandId>,
    pub(crate) status: ShortcutStatus,
    store: Option<SettingsStore>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ShortcutValidationError {
    UnknownCommand,
    NotEditable(&'static str),
    InvalidKeystroke(String),
    ReservedInput(&'static str),
    DuplicateCommand(&'static str),
    BarePrintable,
    GlobalNeedsModifier,
}

impl ShortcutPreferences {
    pub(crate) fn from_json(raw: &str) -> Self {
        serde_json::from_str(raw).unwrap_or_default()
    }

    pub(crate) fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{\"overrides\":[]}".to_string())
    }

    pub(crate) fn set_override(&mut self, command: ShortcutCommandId, keystroke: String) {
        self.restore_default(command);
        self.overrides.push(ShortcutOverride { command, keystroke });
    }

    pub(crate) fn restore_default(&mut self, command: ShortcutCommandId) {
        self.overrides.retain(|entry| entry.command != command);
    }

    pub(crate) fn restore_all_defaults(&mut self) {
        self.overrides.clear();
    }

    fn override_for(&self, command: ShortcutCommandId) -> Option<&str> {
        self.overrides
            .iter()
            .rev()
            .find(|entry| entry.command == command)
            .map(|entry| entry.keystroke.as_str())
    }
}

impl Default for ShortcutSettingsState {
    fn default() -> Self {
        Self::new(ShortcutPreferences::default(), None)
    }
}

impl ShortcutSettingsState {
    pub(crate) fn load_from_store(store: SettingsStore) -> Self {
        let prefs = store
            .get_string(SHORTCUT_PREFS_KEY)
            .ok()
            .flatten()
            .map(|raw| ShortcutPreferences::from_json(&raw))
            .unwrap_or_default();
        Self::new(prefs, Some(store))
    }

    fn new(prefs: ShortcutPreferences, store: Option<SettingsStore>) -> Self {
        let effective = effective_shortcuts(&prefs);
        Self {
            prefs,
            effective,
            recording: None,
            status: ShortcutStatus::default(),
            store,
        }
    }

    pub(crate) fn begin_recording(&mut self, command: ShortcutCommandId) {
        self.recording = Some(command);
        self.status = ShortcutStatus {
            message: Some(ui::i18n::LocalizedText::new(
                "shortcuts.type_a_new_shortcut",
            )),
            is_error: false,
        };
    }

    pub(crate) fn restore_default(&mut self, command: ShortcutCommandId) {
        self.prefs.restore_default(command);
        self.refresh_and_save(ui::i18n::LocalizedText::new("shortcuts.shortcut_restored"));
    }

    pub(crate) fn restore_all_defaults(&mut self) {
        self.prefs.restore_all_defaults();
        self.refresh_and_save(ui::i18n::LocalizedText::new(
            "shortcuts.keyboard_shortcuts_restored",
        ));
    }

    pub(crate) fn command_for_keystroke(&self, keystroke: &Keystroke) -> Option<ShortcutCommandId> {
        let source = idea_assign::canonical_source(keystroke);
        let matches = |entry: &&EffectiveShortcutEntry| {
            entry.current_keystroke.as_deref() == Some(source.as_str())
        };
        let custom = self
            .effective
            .iter()
            .filter(|entry| entry.modified)
            .find(matches);
        custom
            .or_else(|| self.effective.iter().find(matches))
            .map(|entry| entry.command)
    }

    pub(crate) fn current_keystroke(&self, command: ShortcutCommandId) -> Option<&str> {
        self.effective
            .iter()
            .find(|entry| entry.command == command)?
            .current_keystroke
            .as_deref()
    }

    pub(crate) fn voice_interaction_keystroke(&self) -> Option<Keystroke> {
        self.effective
            .iter()
            .find(|entry| entry.command == ShortcutCommandId::VoiceInteraction)?
            .current_keystroke
            .as_deref()
            .and_then(|raw| Keystroke::parse_with_os(raw, gpui::OperatingSystem::Mac).ok())
    }

    pub(crate) fn voice_interaction_label(&self) -> String {
        keystroke_label(
            self.effective
                .iter()
                .find(|entry| entry.command == ShortcutCommandId::VoiceInteraction)
                .and_then(|entry| entry.current_keystroke.as_deref()),
        )
    }

    pub(crate) fn record_keystroke(&mut self, keystroke: &Keystroke) -> bool {
        let Some(command) = self.recording else {
            return false;
        };

        if command != ShortcutCommandId::ExitFocus
            && keystroke.key == "escape"
            && !keystroke.modifiers.modified()
        {
            self.recording = None;
            self.status = ShortcutStatus {
                message: Some(ui::i18n::LocalizedText::new(
                    "shortcuts.recording_cancelled",
                )),
                is_error: false,
            };
            return true;
        }

        let source = idea_assign::canonical_source(keystroke);
        match validate_shortcut_change(command, &source, &self.effective) {
            Ok(()) => {
                self.prefs.set_override(command, source);
                self.recording = None;
                self.refresh_and_save(ui::i18n::LocalizedText::new("shortcuts.shortcut_saved"));
            }
            Err(error) => {
                self.status = ShortcutStatus {
                    message: Some(error.to_string().into()),
                    is_error: true,
                };
            }
        }
        true
    }

    fn refresh_and_save(&mut self, success_message: ui::i18n::LocalizedText) {
        self.effective = effective_shortcuts(&self.prefs);
        match self
            .store
            .as_ref()
            .map(|store| store.set_string(SHORTCUT_PREFS_KEY, &self.prefs.to_json()))
        {
            Some(Err(error)) => {
                self.status = ShortcutStatus {
                    message: Some(ui::i18n::message(
                        "shortcuts.could_not_save_shortcuts_error",
                        &[("error", (error).to_string())],
                    )),
                    is_error: true,
                };
            }
            _ => {
                self.status = ShortcutStatus {
                    message: Some(success_message),
                    is_error: false,
                };
            }
        }
    }
}

impl fmt::Display for ShortcutValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let titled = |key: &'static str, title: &'static str| {
            ui::i18n::message(key, &[("title", ui::i18n::text(title).to_string())])
        };
        match self {
            Self::UnknownCommand => {
                f.write_str(ui::i18n::text("shortcuts.unknown_shortcut_command"))
            }
            Self::NotEditable(title) => {
                write!(f, "{}", titled("shortcuts.title_cannot_be_edited", title))
            }
            Self::InvalidKeystroke(raw) => write!(
                f,
                "{}",
                ui::i18n::message(
                    "shortcuts.raw_is_not_a_valid_shortcut",
                    &[("raw", raw.clone())]
                )
            ),
            Self::ReservedInput(title) => {
                write!(f, "{}", titled("shortcuts.reserved_by_title", title))
            }
            Self::DuplicateCommand(title) => {
                write!(f, "{}", titled("shortcuts.already_used_by_title", title))
            }
            Self::BarePrintable => f.write_str(ui::i18n::text(
                "shortcuts.use_a_modifier_key_for_text_shortcuts",
            )),
            Self::GlobalNeedsModifier => {
                f.write_str(ui::i18n::text("shortcuts.global_shortcut_needs_modifier"))
            }
        }
    }
}

pub(crate) fn effective_shortcuts(prefs: &ShortcutPreferences) -> Vec<EffectiveShortcutEntry> {
    default_shortcut_entries()
        .iter()
        .map(|entry| {
            let override_keystroke = prefs
                .override_for(entry.command)
                .and_then(normalize_user_keystroke);
            let current_keystroke =
                override_keystroke.or_else(|| entry.default_keystroke.map(str::to_string));
            EffectiveShortcutEntry {
                command: entry.command,
                category: entry.category,
                title: entry.title,
                hint: entry.hint,
                default_keystroke: entry.default_keystroke,
                modified: current_keystroke.as_deref() != entry.default_keystroke,
                current_keystroke,
                editable: entry.editable,
            }
        })
        .collect()
}

pub(crate) fn validate_shortcut_change(
    command: ShortcutCommandId,
    candidate: &str,
    effective: &[EffectiveShortcutEntry],
) -> Result<(), ShortcutValidationError> {
    let normalized = normalize_user_keystroke(candidate)
        .ok_or_else(|| ShortcutValidationError::InvalidKeystroke(candidate.to_string()))?;
    let parsed = Keystroke::parse_with_os(&normalized, gpui::OperatingSystem::Mac)
        .map_err(|_| ShortcutValidationError::InvalidKeystroke(candidate.to_string()))?;
    let target = effective
        .iter()
        .find(|entry| entry.command == command)
        .ok_or(ShortcutValidationError::UnknownCommand)?;
    if !target.editable {
        return Err(ShortcutValidationError::NotEditable(target.title));
    }
    if is_bare_printable(&parsed) {
        return Err(ShortcutValidationError::BarePrintable);
    }
    if command == ShortcutCommandId::ToggleIsland
        && crate::island::hotkey::Chord::parse(&normalized).is_err()
    {
        return Err(ShortcutValidationError::GlobalNeedsModifier);
    }
    if let Some(behavior) = reserved_behavior_for(&normalized) {
        return Err(ShortcutValidationError::ReservedInput(behavior.title));
    }
    if let Some(conflict) = effective.iter().find(|entry| {
        entry.command != command && entry.current_keystroke.as_deref() == Some(normalized.as_str())
    }) {
        return Err(ShortcutValidationError::DuplicateCommand(conflict.title));
    }
    Ok(())
}

pub(crate) fn keystroke_label(source: Option<&str>) -> String {
    match source {
        Some(source) => Keystroke::parse_with_os(source, gpui::OperatingSystem::Mac)
            .map(|keystroke| keystroke.display(gpui::OperatingSystem::Mac).to_string())
            .unwrap_or_else(|_| source.to_string()),
        None => ui::i18n::text("shortcuts.not_set").to_string(),
    }
}

fn normalize_user_keystroke(source: &str) -> Option<String> {
    let keystroke = Keystroke::parse_with_os(source, gpui::OperatingSystem::Mac).ok()?;
    if is_modifier_key(&keystroke.key) {
        return None;
    }
    Some(keystroke.unparse(gpui::OperatingSystem::Mac))
}

fn is_modifier_key(key: &str) -> bool {
    matches!(
        key,
        "shift" | "control" | "alt" | "platform" | "function" | "cmd" | "ctrl"
    )
}

fn is_bare_printable(keystroke: &Keystroke) -> bool {
    !keystroke.modifiers.modified() && keystroke.key.chars().count() == 1
}

fn reserved_behavior_for(normalized: &str) -> Option<&'static ReadOnlyShortcutBehavior> {
    read_only_behaviors().iter().find(|behavior| {
        behavior.keystroke == normalized
            || (behavior.title == "shortcuts.arrow_navigation"
                && matches!(normalized, "up" | "down" | "left" | "right"))
    })
}

#[cfg(test)]
#[path = "../tests/unit/shortcuts_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/unit/desktop_shortcuts_tests.rs"]
mod desktop_tests;
