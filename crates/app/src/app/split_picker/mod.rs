//! 分屏快捷建卡流程：方向入口、键盘拦截与状态分发。

mod view;

use super::command_dock::agent_icon;
use super::{AppScreen, MultisoulApp};
use crate::effects::dispatch_receipt::{COMMAND_DOCK_BOTTOM_PX, COMMAND_DOCK_HEIGHT_PX};
use crate::shortcuts::idea_assign::split_card_kind_for_command;
use crate::shortcuts::ShortcutCommandId;
use canvas::{AgentProfile, CanvasRect, SplitDirection, Vec2, Viewport};
use gpui::{Context, KeyDownEvent, Window};
use runtime::{SplitCardKind, SplitFlowOutcome, SplitRejection};
use ui::icons::ToolbarIcon;

const SPLIT_PICKER_WIDTH_PX: f32 = 286.0;
const SPLIT_PICKER_MAX_HEIGHT_PX: f32 = 372.0;
const SPLIT_PICKER_EDGE_MARGIN_PX: f32 = 12.0;

impl MultisoulApp {
    pub(crate) fn on_split_direction_shortcut(
        &mut self,
        direction: SplitDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.screen, AppScreen::DesktopWorkspace) {
            if let Some(project) = self.expanded_desktop_project() {
                let focus = project.read(cx).focus_handle.clone();
                window.focus(&focus, cx);
                // 宿主仍在 update 借用帧中，延后到当前 effect 周期末尾再转发，避免子项目回写宿主时重入 panic。
                window.defer(cx, move |window, cx| {
                    project.update(cx, |project, cx| {
                        project.on_split_direction_shortcut(direction, window, cx);
                    });
                });
            }
            return;
        }
        if !matches!(self.screen, AppScreen::Canvas) {
            return;
        }
        self.interaction.close_layout_menu();
        self.interaction.close_new_menu();
        self.agent_queue_ui.close();
        let target = self.split_target();
        let visible_count = self.visible_card_count();
        let availability = self.split_availability(target);
        let outcome = self.interaction.split_flow.trigger_direction(
            direction,
            target,
            visible_count,
            availability,
        );
        self.apply_split_flow_outcome(outcome, window, cx);
    }

    pub(crate) fn begin_split_from_layout_menu(
        &mut self,
        direction: SplitDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.interaction.close_layout_menu();
        self.focus_handle.focus(window, cx);
        self.on_split_direction_shortcut(direction, window, cx);
    }

    pub(crate) fn handle_split_flow_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.interaction.split_flow.is_open() {
            return false;
        }

        if let Some(command) = self.shortcuts.command_for_keystroke(&ev.keystroke) {
            match command {
                ShortcutCommandId::SplitRight => {
                    self.on_split_direction_shortcut(SplitDirection::Right, window, cx);
                    cx.stop_propagation();
                    return true;
                }
                ShortcutCommandId::SplitDown => {
                    self.on_split_direction_shortcut(SplitDirection::Down, window, cx);
                    cx.stop_propagation();
                    return true;
                }
                ShortcutCommandId::ExitFocus => {
                    let outcome = self.interaction.split_flow.cancel();
                    self.apply_split_flow_outcome(outcome, window, cx);
                    cx.stop_propagation();
                    return true;
                }
                other => {
                    if let Some(kind) = split_card_kind_for_command(other) {
                        let outcome = self.interaction.split_flow.confirm_kind(kind);
                        self.apply_split_flow_outcome(outcome, window, cx);
                        cx.stop_propagation();
                        return true;
                    }
                    if cancels_and_passes_through(other) {
                        self.interaction.close_split_flow();
                        cx.notify();
                        return false;
                    }
                }
            }
        }

        let modifiers = ev.keystroke.modifiers;
        let no_cmd_ctrl_alt = !modifiers.platform && !modifiers.control && !modifiers.alt;
        if no_cmd_ctrl_alt && !modifiers.shift {
            match ev.keystroke.key.as_str() {
                "escape" => {
                    let outcome = self.interaction.split_flow.cancel();
                    self.apply_split_flow_outcome(outcome, window, cx);
                    cx.stop_propagation();
                    return true;
                }
                "enter" => {
                    let outcome = self.interaction.split_flow.confirm_selected();
                    self.apply_split_flow_outcome(outcome, window, cx);
                    cx.stop_propagation();
                    return true;
                }
                "up" => {
                    let outcome = self.interaction.split_flow.move_selection(-1);
                    self.apply_split_flow_outcome(outcome, window, cx);
                    cx.stop_propagation();
                    return true;
                }
                "down" => {
                    let outcome = self.interaction.split_flow.move_selection(1);
                    self.apply_split_flow_outcome(outcome, window, cx);
                    cx.stop_propagation();
                    return true;
                }
                "backspace" => {
                    let outcome = self.interaction.split_flow.pop_query_char();
                    self.apply_split_flow_outcome(outcome, window, cx);
                    cx.stop_propagation();
                    return true;
                }
                key if key.len() == 1 => {
                    if let Some(digit @ 1..=9) = key
                        .chars()
                        .next()
                        .and_then(|c| c.to_digit(10))
                        .map(|d| d as u8)
                    {
                        let outcome = self.interaction.split_flow.select_digit(digit);
                        self.apply_split_flow_outcome(outcome, window, cx);
                        cx.stop_propagation();
                        return true;
                    }
                }
                _ => {}
            }
        }

        if no_cmd_ctrl_alt {
            if let Some(ch) = filter_char_from_keystroke(&ev.keystroke) {
                let outcome = self.interaction.split_flow.push_query_char(ch);
                self.apply_split_flow_outcome(outcome, window, cx);
                cx.stop_propagation();
                return true;
            }
        }

        // 待分屏浮层打开期间吞掉其余按键，避免漏进底层终端 PTY。
        cx.stop_propagation();
        true
    }

    pub(super) fn confirm_split_kind_from_ui(
        &mut self,
        kind: SplitCardKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let outcome = self.interaction.split_flow.confirm_kind(kind);
        self.apply_split_flow_outcome(outcome, window, cx);
    }

    fn apply_split_flow_outcome(
        &mut self,
        outcome: SplitFlowOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            SplitFlowOutcome::Opened
            | SplitFlowOutcome::DirectionSwitched(_)
            | SplitFlowOutcome::QueryUpdated
            | SplitFlowOutcome::SelectionMoved => {
                self.clear_split_notice(cx);
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
            SplitFlowOutcome::Confirm { kind, split } => {
                self.clear_split_notice(cx);
                match kind {
                    SplitCardKind::Terminal => {
                        if self
                            .create_terminal(split.map(|req| (req.target, req.direction)), window)
                        {
                            self.focus_handle.focus(window, cx);
                            self.wake_animation_frame_loop();
                        }
                    }
                    SplitCardKind::Agent(profile) => {
                        self.spawn_agent_card_with_split(profile, split, window, cx);
                        self.focus_handle.focus(window, cx);
                        self.wake_animation_frame_loop();
                    }
                }
                cx.notify();
            }
            SplitFlowOutcome::Cancelled => {
                cx.notify();
            }
            SplitFlowOutcome::Rejected(rejection) => {
                let key = match rejection {
                    SplitRejection::SelectCardFirst => "chrome.split_select",
                    SplitRejection::TooSmall => "chrome.split_too_small",
                };
                self.set_split_notice(ui::i18n::LocalizedText::new(key), cx);
                cx.notify();
            }
            SplitFlowOutcome::BlockedBySize { .. } | SplitFlowOutcome::Ignored => {
                cx.notify();
            }
        }
    }

    fn set_split_notice(&mut self, message: ui::i18n::LocalizedText, cx: &mut Context<Self>) {
        self.sync_split_notice(Some(message), cx);
    }

    fn clear_split_notice(&mut self, cx: &mut Context<Self>) {
        self.sync_split_notice(None, cx);
    }

    fn sync_split_notice(
        &mut self,
        message: Option<ui::i18n::LocalizedText>,
        cx: &mut Context<Self>,
    ) {
        self.workspace_state.error = message.clone();
        if let Some(host) = self.desktop_host.clone() {
            // 调用方可能正处于宿主 update 帧中，延后回写宿主提示以避免 GPUI 实体重入 lease panic。
            cx.defer(move |cx| {
                let _ = host.update(cx, |host, cx| {
                    host.desktop_workspace.error = message;
                    cx.notify();
                });
            });
        }
    }

    pub(crate) fn split_picker_screen_rect(&self, win_w: f32, win_h: f32) -> Option<CanvasRect> {
        let session = self.interaction.split_flow.session()?;
        let vp = self.runtime.document.viewport;
        let area = self.canvas_area_for_screen_size(vp, win_w, win_h);
        let preview = self.split_preview_canvas_rect(session.mode, area, vp.zoom)?;
        let preview_screen = view::screen_rect_from_canvas(vp, preview);
        Some(self.picker_rect_for_preview(preview_screen, win_w, win_h))
    }

    pub(super) fn canvas_area_for_screen_size(
        &self,
        vp: Viewport,
        win_w: f32,
        win_h: f32,
    ) -> CanvasRect {
        let origin = vp.screen_to_canvas(Vec2::ZERO);
        let zoom = vp.zoom.max(0.001);
        CanvasRect::new(origin.x, origin.y, win_w / zoom, win_h / zoom)
    }

    pub(super) fn picker_rect_for_preview(
        &self,
        preview: CanvasRect,
        win_w: f32,
        win_h: f32,
    ) -> CanvasRect {
        let bottom_margin = if self.desktop_host.is_some() {
            SPLIT_PICKER_EDGE_MARGIN_PX
        } else {
            COMMAND_DOCK_BOTTOM_PX + COMMAND_DOCK_HEIGHT_PX + SPLIT_PICKER_EDGE_MARGIN_PX
        };
        let width =
            SPLIT_PICKER_WIDTH_PX.min((win_w - SPLIT_PICKER_EDGE_MARGIN_PX * 2.0).max(200.0));
        let height = SPLIT_PICKER_MAX_HEIGHT_PX
            .min((win_h - SPLIT_PICKER_EDGE_MARGIN_PX - bottom_margin).max(180.0));
        let cx = preview.origin.x + preview.size.x * 0.5;
        let cy = preview.origin.y + preview.size.y * 0.5;
        let max_left =
            (win_w - width - SPLIT_PICKER_EDGE_MARGIN_PX).max(SPLIT_PICKER_EDGE_MARGIN_PX);
        let max_top = (win_h - height - bottom_margin).max(SPLIT_PICKER_EDGE_MARGIN_PX);
        let left = (cx - width * 0.5).clamp(SPLIT_PICKER_EDGE_MARGIN_PX, max_left);
        let top = (cy - height * 0.5).clamp(SPLIT_PICKER_EDGE_MARGIN_PX, max_top);
        CanvasRect::new(left, top, width, height)
    }
}

fn cancels_and_passes_through(command: ShortcutCommandId) -> bool {
    matches!(
        command,
        ShortcutCommandId::ToggleSettings
            | ShortcutCommandId::FocusCommandInput
            | ShortcutCommandId::NewWorkspace
            | ShortcutCommandId::AddProject
            | ShortcutCommandId::SwitchWorkspace
            | ShortcutCommandId::PreviousWorkspace
            | ShortcutCommandId::NextWorkspace
            | ShortcutCommandId::PreviousProject
            | ShortcutCommandId::NextProject
            | ShortcutCommandId::ExpandSelectedProject
            | ShortcutCommandId::ShowProjectOverview
            | ShortcutCommandId::ShowWorkspaceDirectory
    )
}

fn filter_char_from_keystroke(keystroke: &gpui::Keystroke) -> Option<char> {
    let raw = keystroke
        .key_char
        .as_deref()
        .unwrap_or(keystroke.key.as_str());
    let mut chars = raw.chars();
    let ch = chars.next()?;
    if chars.next().is_some() || ch.is_ascii_digit() {
        return None;
    }
    (ch.is_alphanumeric() || ch == '-' || ch == ' ').then_some(ch)
}

pub(super) fn split_kind_icon(kind: SplitCardKind) -> ToolbarIcon {
    match kind {
        SplitCardKind::Terminal => ToolbarIcon::Terminal,
        SplitCardKind::Agent(profile) => agent_icon(profile),
    }
}

pub(super) fn split_kind_title(kind: SplitCardKind) -> &'static str {
    match kind {
        SplitCardKind::Terminal => ui::i18n::text("cards.terminal"),
        SplitCardKind::Agent(profile) => profile.display_title(),
    }
}

pub(super) fn split_picker_row_selector(kind: SplitCardKind) -> &'static str {
    match kind {
        SplitCardKind::Terminal => "split-picker-terminal",
        SplitCardKind::Agent(AgentProfile::Claude) => "split-picker-claude",
        SplitCardKind::Agent(AgentProfile::Codex) => "split-picker-codex",
        SplitCardKind::Agent(AgentProfile::Cursor) => "split-picker-cursor",
        SplitCardKind::Agent(AgentProfile::OpenCode) => "split-picker-opencode",
        SplitCardKind::Agent(AgentProfile::Grok) => "split-picker-grok",
        SplitCardKind::Agent(AgentProfile::Kimi) => "split-picker-kimi",
        SplitCardKind::Agent(AgentProfile::Pi) => "split-picker-pi",
        SplitCardKind::Agent(AgentProfile::Hermes) => "split-picker-hermes",
        SplitCardKind::Agent(AgentProfile::ZCode) => "split-picker-zcode",
        SplitCardKind::Agent(AgentProfile::InfCode) => "split-picker-infcode",
        SplitCardKind::Agent(AgentProfile::Antigravity) => "split-picker-antigravity",
    }
}

pub(super) fn command_for_split_card_kind(kind: SplitCardKind) -> ShortcutCommandId {
    match kind {
        SplitCardKind::Terminal => ShortcutCommandId::NewTerminal,
        SplitCardKind::Agent(AgentProfile::Claude) => ShortcutCommandId::NewClaudeAgent,
        SplitCardKind::Agent(AgentProfile::Codex) => ShortcutCommandId::NewCodexAgent,
        SplitCardKind::Agent(AgentProfile::Cursor) => ShortcutCommandId::NewCursorAgent,
        SplitCardKind::Agent(AgentProfile::OpenCode) => ShortcutCommandId::NewOpenCodeAgent,
        SplitCardKind::Agent(AgentProfile::Grok) => ShortcutCommandId::NewGrokAgent,
        SplitCardKind::Agent(AgentProfile::Kimi) => ShortcutCommandId::NewKimiAgent,
        SplitCardKind::Agent(AgentProfile::Pi) => ShortcutCommandId::NewPiAgent,
        SplitCardKind::Agent(AgentProfile::Hermes) => ShortcutCommandId::NewHermesAgent,
        SplitCardKind::Agent(AgentProfile::ZCode) => ShortcutCommandId::NewZCodeAgent,
        SplitCardKind::Agent(AgentProfile::InfCode) => ShortcutCommandId::NewInfCodeAgent,
        SplitCardKind::Agent(AgentProfile::Antigravity) => ShortcutCommandId::NewAntigravityAgent,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/split_picker_flow_tests.rs"]
mod tests;
