//! App-layer voice interaction state shared by keyboard and bottom bar entrypoints.

use gpui::{Keystroke, Modifiers, Task};

mod error;

pub(crate) type ActiveSpeechSession = super::recognition::AsrRecordingSession;

const DEFAULT_CAPTION_EXPANDED: bool = true;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum VoiceTrigger {
    Shortcut,
}

/// 语音条按视觉状态渲染，录音流程的阶段映射集中在 `VoiceControlState::visual`。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum VoiceVisual {
    Idle,
    Recording,
    Processing,
    Success,
    Error,
}

impl VoiceVisual {
    pub(crate) fn dock_label(self) -> &'static str {
        match self {
            Self::Idle => ui::i18n::text("common.voice"),
            Self::Recording => ui::i18n::text("chrome.listening"),
            Self::Processing => ui::i18n::text("chrome.thinking"),
            Self::Success => ui::i18n::text("common.ready"),
            Self::Error => ui::i18n::text("guide.needs_attention"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum VoicePhase {
    Idle,
    Recording { trigger: VoiceTrigger },
    Transcribing,
    Executed { message: String },
    TranscriptOnly { transcript: String, reason: String },
    Error { message: ui::i18n::LocalizedText },
}

pub(crate) struct VoiceControlState {
    phase: VoicePhase,
    microphone_settings_recovery_available: bool,
    speech_session: Option<ActiveSpeechSession>,
    /// Holds the outer permission/finish task for the current voice recording.
    speech_task: Option<Task<()>>,
    /// Holds the partials-receive loop task separately so it is never overwritten
    /// by the permission or finish task, and continues running until the channel
    /// closes naturally after `session.finish()` drops the sender.
    partials_task: Option<Task<()>>,
    duration_limit_task: Option<Task<()>>,
    pub(crate) partial_text: String,
    transcribing_message: Option<ui::i18n::LocalizedText>,
    last_duration_limit_feedback: Option<ui::i18n::LocalizedText>,
    #[cfg(feature = "e2e-test-support")]
    result_application_delay: Option<std::time::Duration>,
    next_recording_generation: u64,
    active_recording_generation: Option<u64>,
    startup_cancellation: asr::RecognitionCancellation,
    caption_expanded: bool,
}

impl Default for VoiceControlState {
    fn default() -> Self {
        Self {
            phase: VoicePhase::Idle,
            microphone_settings_recovery_available: false,
            speech_session: None,
            speech_task: None,
            partials_task: None,
            duration_limit_task: None,
            partial_text: String::new(),
            transcribing_message: None,
            last_duration_limit_feedback: None,
            #[cfg(feature = "e2e-test-support")]
            result_application_delay: None,
            next_recording_generation: 0,
            active_recording_generation: None,
            startup_cancellation: asr::RecognitionCancellation::new(),
            caption_expanded: DEFAULT_CAPTION_EXPANDED,
        }
    }
}

impl VoiceControlState {
    pub(crate) fn phase(&self) -> &VoicePhase {
        &self.phase
    }

    /// 命令执行成功后静默回到空闲。只完成转写时保留完成提示，让用户知道已收到语音。
    pub(crate) fn visual(&self) -> VoiceVisual {
        match self.phase {
            VoicePhase::Idle | VoicePhase::Executed { .. } => VoiceVisual::Idle,
            VoicePhase::Recording { .. } => VoiceVisual::Recording,
            VoicePhase::Transcribing => VoiceVisual::Processing,
            VoicePhase::TranscriptOnly { .. } => VoiceVisual::Success,
            VoicePhase::Error { .. } => VoiceVisual::Error,
        }
    }

    pub(crate) fn begin_recording(&mut self, trigger: VoiceTrigger) -> bool {
        match self.phase {
            VoicePhase::Recording { .. } | VoicePhase::Transcribing => false,
            VoicePhase::Idle
            | VoicePhase::Executed { .. }
            | VoicePhase::TranscriptOnly { .. }
            | VoicePhase::Error { .. } => {
                self.startup_cancellation.cancel();
                self.startup_cancellation = asr::RecognitionCancellation::new();
                self.partial_text.clear();
                self.next_recording_generation = self.next_recording_generation.wrapping_add(1);
                self.active_recording_generation = Some(self.next_recording_generation);
                self.last_duration_limit_feedback = None;
                self.reset_caption_to_default();
                self.phase = VoicePhase::Recording { trigger };
                true
            }
        }
    }

    pub(crate) fn finish_recording(&mut self, trigger: VoiceTrigger) -> bool {
        if self.is_recording_from(trigger) {
            if self.speech_session.is_none() {
                self.startup_cancellation.cancel();
            }
            self.active_recording_generation = None;
            self.phase = VoicePhase::Transcribing;
            self.transcribing_message = None;
            true
        } else {
            false
        }
    }

    pub(crate) fn finish_recording_at_duration_limit(&mut self) -> bool {
        if matches!(self.phase, VoicePhase::Recording { .. }) {
            self.active_recording_generation = None;
            self.phase = VoicePhase::Transcribing;
            let message =
                ui::i18n::LocalizedText::new("chrome.azure_60_second_limit_reached_transcribing");
            self.transcribing_message = Some(message.clone());
            self.last_duration_limit_feedback = Some(message);
            true
        } else {
            false
        }
    }

    pub(crate) fn is_recording_from(&self, trigger: VoiceTrigger) -> bool {
        matches!(self.phase, VoicePhase::Recording { trigger: active } if active == trigger)
    }

    pub(crate) fn set_executed(&mut self, message: impl Into<String>) {
        self.phase = VoicePhase::Executed {
            message: message.into(),
        };
    }

    pub(crate) fn set_transcript_only(
        &mut self,
        transcript: impl Into<String>,
        reason: impl Into<String>,
    ) {
        self.reset_caption_to_default();
        self.phase = VoicePhase::TranscriptOnly {
            transcript: transcript.into(),
            reason: reason.into(),
        };
    }

    pub(crate) fn set_error(&mut self, message: impl Into<ui::i18n::LocalizedText>) {
        self.active_recording_generation = None;
        self.microphone_settings_recovery_available = false;
        self.phase = VoicePhase::Error {
            message: message.into(),
        };
    }

    pub(crate) fn set_speech_session(&mut self, session: ActiveSpeechSession) {
        self.speech_session = Some(session);
    }

    #[cfg(feature = "e2e-test-support")]
    pub(crate) fn has_speech_session(&self) -> bool {
        self.speech_session.is_some()
    }

    pub(crate) fn last_duration_limit_feedback(&self) -> Option<&str> {
        self.last_duration_limit_feedback.as_deref()
    }

    #[cfg(feature = "e2e-test-support")]
    pub(crate) fn set_result_application_delay(&mut self, delay: Option<std::time::Duration>) {
        self.result_application_delay = delay;
    }

    #[cfg(feature = "e2e-test-support")]
    pub(crate) fn result_application_delay(&self) -> Option<std::time::Duration> {
        self.result_application_delay
    }

    pub(crate) fn set_speech_task(&mut self, task: Task<()>) {
        self.speech_task = Some(task);
    }

    pub(crate) fn recording_generation(&self) -> u64 {
        self.next_recording_generation
    }

    pub(crate) fn accepts_recording_start(&self, generation: u64) -> bool {
        self.active_recording_generation == Some(generation)
            && matches!(self.phase, VoicePhase::Recording { .. })
    }

    pub(crate) fn accepts_recording_result(&self, generation: u64) -> bool {
        self.next_recording_generation == generation
            && matches!(self.phase, VoicePhase::Transcribing)
    }

    pub(crate) fn set_partials_task(&mut self, task: Task<()>) {
        self.partials_task = Some(task);
    }

    pub(crate) fn set_duration_limit_task(&mut self, task: Task<()>) {
        self.duration_limit_task = Some(task);
    }

    pub(crate) fn asr_duration_limit_reached(&self) -> bool {
        self.speech_session
            .as_ref()
            .is_some_and(ActiveSpeechSession::reached_duration_limit)
    }

    pub(crate) fn clear_speech_task(&mut self) {
        self.speech_task = None;
    }
    pub(crate) fn startup_cancellation(&self) -> asr::RecognitionCancellation {
        self.startup_cancellation.clone()
    }
    pub(crate) fn cancel_speech_task(&mut self) {
        self.startup_cancellation.cancel();
        self.speech_task = None;
        self.partials_task = None;
        self.duration_limit_task = None;
    }
    pub(crate) fn take_speech_session(&mut self) -> Option<ActiveSpeechSession> {
        self.speech_session.take()
    }
    pub(crate) fn cancel_speech_session(&mut self) {
        if let Some(session) = self.speech_session.take() {
            session.cancel();
        }
        self.partials_task = None;
        self.duration_limit_task = None;
    }
    pub(crate) fn stop_for_model_switch(&mut self) {
        self.next_recording_generation = self.next_recording_generation.wrapping_add(1);
        self.active_recording_generation = None;
        self.cancel_speech_task();
        self.cancel_speech_session();
        self.phase = VoicePhase::Idle;
        self.partial_text.clear();
        self.transcribing_message = None;
        self.reset_caption_to_default();
    }
    pub(crate) fn caption_text(&self) -> Option<&str> {
        match &self.phase {
            VoicePhase::Recording { .. } if !self.partial_text.trim().is_empty() => {
                Some(self.partial_text.as_str())
            }
            VoicePhase::TranscriptOnly { transcript, .. } if !transcript.trim().is_empty() => {
                Some(transcript.as_str())
            }
            _ => None,
        }
    }
    pub(crate) fn caption_expanded(&self) -> bool {
        self.caption_expanded
    }
    pub(crate) fn reset_caption_to_default(&mut self) {
        self.caption_expanded = DEFAULT_CAPTION_EXPANDED;
    }
    pub(crate) fn toggle_caption_expanded(&mut self) {
        self.caption_expanded = !self.caption_expanded;
    }
    pub(crate) fn label(&self) -> String {
        match &self.phase {
            VoicePhase::Idle => ui::i18n::text("common.voice").to_string(),
            VoicePhase::Recording { .. } => {
                if self.partial_text.is_empty() {
                    ui::i18n::text("chrome.listening_2").to_string()
                } else {
                    self.partial_text.clone()
                }
            }
            VoicePhase::Transcribing => self
                .transcribing_message
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_else(|| ui::i18n::text("chrome.transcribing").to_string()),
            VoicePhase::Executed { message } => message.clone(),
            VoicePhase::TranscriptOnly { transcript, .. } => transcript.clone(),
            VoicePhase::Error { message } => message.to_string(),
        }
    }
}

pub(crate) fn matches_configured_voice_shortcut(
    keystroke: &Keystroke,
    configured: Option<&Keystroke>,
) -> bool {
    configured.is_some_and(|expected| {
        keystroke.key == expected.key
            && keystroke.modifiers.platform == expected.modifiers.platform
            && keystroke.modifiers.control == expected.modifiers.control
            && keystroke.modifiers.alt == expected.modifiers.alt
            && keystroke.modifiers.shift == expected.modifiers.shift
            && keystroke.modifiers.function == expected.modifiers.function
    })
}

pub(crate) fn is_voice_hold_release(keystroke: &Keystroke, configured: Option<&Keystroke>) -> bool {
    configured.is_some_and(|expected| keystroke.key == expected.key)
}

pub(crate) fn is_voice_hold_modifier_release(
    modifiers: &Modifiers,
    configured: Option<&Keystroke>,
) -> bool {
    let Some(expected) = configured else {
        return false;
    };
    (expected.modifiers.platform && !modifiers.platform)
        || (expected.modifiers.control && !modifiers.control)
        || (expected.modifiers.alt && !modifiers.alt)
        || (expected.modifiers.shift && !modifiers.shift)
        || (expected.modifiers.function && !modifiers.function)
}

#[cfg(test)]
#[path = "../../../tests/unit/voice_recording_generation_tests.rs"]
mod recording_generation_tests;

#[cfg(test)]
#[path = "../../../tests/unit/voice_control_tests.rs"]
mod tests;
