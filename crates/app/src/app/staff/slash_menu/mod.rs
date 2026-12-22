//! 幕僚输入框 `/` 技能菜单发现、键盘交互、技能复验与提交分流。

mod menu;
pub(crate) mod state;

pub(crate) use state::{
    ClearConversationConfirm, PendingAfterClearMessage, SelectedStaffSkill, StaffSlashState,
};

use super::composer_model_picker::state::step_menu_highlight;
use super::*;
use crate::app::brain_host::config as brain_config;
use brain::skills::{
    default_global_skill_roots, discover_skills, filter_slash_candidates, load_skill_instruction,
    parse_composer_submission, parse_slash_query, DiscoveredSkill, ParsedComposerSubmission,
    ProjectSkillRoot, SkillDiscoveryRoots, SkillUnavailableReason, SlashCandidate,
};
use gpui::{Entity, Focusable, KeyDownEvent, Window};
use norma::protocol::MessageIntent;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use ui::component::input::TextareaState;
use ui::i18n::text as t;

const SKILLS_CACHE_TTL: Duration = Duration::from_secs(15);

pub(crate) fn localize_skill_unavailable(
    reason: &SkillUnavailableReason,
) -> ui::i18n::LocalizedText {
    match reason {
        SkillUnavailableReason::NotFound(name) => {
            ui::i18n::message("staff.skills.not_found", &[("name", name.clone())])
        }
        SkillUnavailableReason::MissingFile(name) => {
            ui::i18n::message("staff.skills.missing_file", &[("name", name.clone())])
        }
        SkillUnavailableReason::Unreadable { name, detail } => ui::i18n::message(
            "staff.skills.unreadable",
            &[("name", name.clone()), ("reason", detail.clone())],
        ),
        SkillUnavailableReason::EmptyContent(name) => {
            ui::i18n::message("staff.skills.empty_content", &[("name", name.clone())])
        }
        SkillUnavailableReason::ForbiddenPath(name) => {
            ui::i18n::message("staff.skills.forbidden_path", &[("name", name.clone())])
        }
    }
}

impl MultisoulApp {
    pub(crate) fn build_staff_skill_roots(&self, ws_id: &str) -> SkillDiscoveryRoots {
        let project_roots = self
            .desktop_workspace
            .areas
            .iter()
            .filter(|a| a.desktop_workspace_id == ws_id)
            .map(|a| ProjectSkillRoot {
                area_id: a.id.clone(),
                project_name: a.display_name.clone(),
                root: a.root.clone(),
            })
            .collect();
        let install_paths = norma::orchestration::InstallPaths::for_current_process().ok();
        let global_roots = dirs::home_dir()
            .map(|home| default_global_skill_roots(&home, install_paths.as_ref()))
            .unwrap_or_default();
        SkillDiscoveryRoots {
            project_roots,
            global_roots,
        }
    }

    pub(crate) fn ensure_staff_skills_loaded(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let menu = &self.staff.ws.slash.menu;
        if menu.skills_loading {
            return;
        }
        let fresh = menu
            .skills_loaded_at
            .is_some_and(|at| at.elapsed() < SKILLS_CACHE_TTL);
        if !force && fresh {
            return;
        }
        let roots = self.build_staff_skill_roots(&ws_id);
        let preferred_area = self
            .staff
            .ws
            .composer_target_area_id
            .clone()
            .or_else(|| self.staff.ws.project_pulse_filter.clone());
        let state_dir = brain_config::state_dir();
        self.staff.ws.slash.menu.skills_loading = true;
        let epoch = self.staff.ws.slash.menu.skills_epoch;
        let work = cx.background_executor().spawn(async move {
            discover_skills(&roots, preferred_area.as_deref(), state_dir.as_deref())
        });
        cx.spawn(async move |app, cx| {
            let skills = work.await;
            let _ = app.update(cx, |app, cx| {
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str())
                    || app.staff.ws.slash.menu.skills_epoch != epoch
                {
                    return;
                }
                app.staff.ws.slash.menu.skills = skills;
                app.staff.ws.slash.menu.skills_loading = false;
                app.staff.ws.slash.menu.skills_loaded_at = Some(Instant::now());
                let count = app.slash_filtered_candidates().len();
                if app.staff.ws.slash.menu.open {
                    app.staff.ws.slash.menu.highlighted = (count > 0).then_some(0);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn slash_filtered_candidates(&self) -> Vec<SlashCandidate> {
        filter_slash_candidates(
            &self.staff.ws.slash.menu.skills,
            &self.staff.ws.slash.menu.query,
        )
    }

    /// 同步输入内容与 `/` 菜单可见状态；仅当菜单显隐或查询变化时返回 `true`。
    pub(in crate::app::staff) fn sync_staff_slash_menu(
        &mut self,
        input: &Entity<TextareaState>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.desktop_workspace.active_id.is_none() {
            let was_open = self.staff.ws.slash.menu.open;
            self.staff.ws.slash.menu.close_immediate();
            return was_open;
        }
        let state = input.read(cx);
        let value = state.value().to_string();
        let cursor = state.cursor();

        if self.staff.ws.slash.menu.dismissed_text.as_deref() != Some(value.as_str()) {
            self.staff.ws.slash.menu.dismissed_text = None;
        }
        let parsed = if self.staff.ws.slash.menu.dismissed_text.is_some() {
            None
        } else {
            parse_slash_query(&value, cursor)
        };

        let Some(slash) = parsed else {
            let was_open = self.staff.ws.slash.menu.open;
            self.staff.ws.slash.menu.close_immediate();
            return was_open;
        };

        let changed = !self.staff.ws.slash.menu.open
            || self.staff.ws.slash.menu.query != slash.query
            || self.staff.ws.slash.menu.replace_range != slash.replace_range;
        self.staff.model_picker.close_immediate();
        self.staff.ws.slash.menu.open = true;
        self.staff.ws.slash.menu.query = slash.query;
        self.staff.ws.slash.menu.replace_range = slash.replace_range;
        let count = self.slash_filtered_candidates().len();
        if count == 0 {
            self.staff.ws.slash.menu.highlighted = None;
        } else if changed
            || self
                .staff
                .ws
                .slash
                .menu
                .highlighted
                .is_none_or(|ix| ix >= count)
        {
            self.staff.ws.slash.menu.highlighted = Some(0);
        }
        self.ensure_staff_skills_loaded(false, cx);
        changed
    }

    pub(in crate::app::staff) fn step_staff_slash_menu(
        &mut self,
        delta: isize,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.desktop_workspace.active_id.is_none() || !self.staff.ws.slash.menu.open {
            return false;
        }
        let count = self.slash_filtered_candidates().len();
        let cur = self.staff.ws.slash.menu.highlighted.filter(|&i| i < count);
        let next = step_menu_highlight(cur, count, delta);
        self.staff.ws.slash.menu.highlighted = next;
        if let Some(ix) = next {
            self.staff.ws.slash.menu.scroll.scroll_to_item(ix);
        }
        self.notify_staff(cx);
        true
    }

    pub(in crate::app::staff) fn handle_slash_menu_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.desktop_workspace.active_id.is_none()
            || !self.staff.ws.slash.menu.open
            || event.keystroke.modifiers.modified()
        {
            return false;
        }
        match event.keystroke.key.as_str() {
            "down" => self.step_staff_slash_menu(1, cx),
            "up" => self.step_staff_slash_menu(-1, cx),
            "escape" => self.dismiss_staff_slash_menu(cx),
            "tab" => self.accept_highlighted_slash_item(window, cx),
            _ => false,
        }
    }

    pub(crate) fn dismiss_staff_slash_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.staff.ws.slash.menu.open {
            return false;
        }
        let text = self
            .staff
            .input
            .as_ref()
            .map(|inp| inp.read(cx).value().to_string());
        self.staff.ws.slash.menu.dismissed_text = text;
        self.staff.ws.slash.menu.close_immediate();
        self.notify_staff(cx);
        true
    }

    pub(in crate::app::staff) fn accept_highlighted_slash_item(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.staff.ws.slash.menu.open {
            return false;
        }
        let candidates = self.slash_filtered_candidates();
        let Some(ix) = self
            .staff
            .ws
            .slash
            .menu
            .highlighted
            .filter(|&i| i < candidates.len())
        else {
            return false;
        };
        let candidate = candidates[ix].clone();
        self.apply_slash_candidate(candidate, window, cx);
        true
    }

    pub(super) fn apply_slash_candidate(
        &mut self,
        candidate: SlashCandidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let replace_range = self.staff.ws.slash.menu.replace_range.clone();
        self.staff.ws.slash.menu.close_immediate();
        self.staff.ws.slash.menu.dismissed_text = None;
        self.staff.error = None;
        match candidate {
            SlashCandidate::ClearCommand => {
                self.request_clear_workspace_conversation(cx);
            }
            SlashCandidate::Skill(skill) => {
                let global = t("staff.skills.scope_global");
                self.staff.ws.slash.selected_skill =
                    Some(SelectedStaffSkill::from_discovered(&skill, global));
                if let Some(input) = self.staff.input.clone() {
                    input.update(cx, |state, cx| {
                        let current = state.value().to_string();
                        if replace_range.end <= current.len()
                            && current.is_char_boundary(replace_range.start)
                            && current.is_char_boundary(replace_range.end)
                        {
                            let rest = current[replace_range.end..].trim_start();
                            state.set_value(rest.to_owned(), window, cx);
                        } else {
                            state.set_value("", window, cx);
                        }
                    });
                    input.focus_handle(cx).focus(window, cx);
                }
                cx.notify();
            }
        }
    }

    /// 拦截并校验工作空间输入框提交（`/clear`、选中技能胶囊、直接 `/skill` 文本或普通消息）；
    /// 若已消费提交动作（包括弹 `/clear` 确认框或后台校验技能并发送）则返回 `true`。
    pub(in crate::app::staff) fn try_submit_workspace_slash_or_skill(
        &mut self,
        raw: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let has_images = !self.staff.images.is_empty();
        let selected = self.staff.ws.slash.selected_skill.clone();
        let selected_name = selected.as_ref().map(|s| s.name.as_str());
        match parse_composer_submission(raw, has_images, selected_name) {
            ParsedComposerSubmission::ClearConversation => {
                self.staff.ws.slash.menu.close_immediate();
                self.request_clear_workspace_conversation(cx);
                true
            }
            ParsedComposerSubmission::InvokeSkill {
                skill_name,
                user_prompt,
            } => {
                self.submit_invoked_skill_async(skill_name, user_prompt, selected, window, cx);
                true
            }
            ParsedComposerSubmission::PlainMessage => false,
        }
    }

    fn submit_invoked_skill_async(
        &mut self,
        skill_name: String,
        user_prompt: String,
        selected: Option<SelectedStaffSkill>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        if self
            .staff
            .ws
            .attached_wish_id
            .as_deref()
            .is_some_and(|id| self.staff.ws.wish_unavailable(id))
        {
            self.staff.ws.attached_wish_id = None;
            cx.notify();
            return;
        }
        let cached_file = selected.as_ref().map(|s| s.skill_file.clone()).or_else(|| {
            self.staff
                .ws
                .slash
                .menu
                .skills
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(&skill_name))
                .map(|s| s.skill_file.clone())
        });
        let roots = self.build_staff_skill_roots(&ws_id);
        let preferred_area = self
            .staff
            .ws
            .composer_target_area_id
            .clone()
            .or_else(|| self.staff.ws.project_pulse_filter.clone());
        let state_dir = brain_config::state_dir();
        let epoch = self.staff.ws.slash.conversation_epoch;
        let weak_window = window.window_handle();
        let work = cx.background_executor().spawn(async move {
            let (resolved_name, skill_file, refreshed): (
                String,
                Option<PathBuf>,
                Option<Vec<DiscoveredSkill>>,
            ) = if let Some(path) = cached_file {
                (skill_name.clone(), Some(path), None)
            } else {
                let scanned =
                    discover_skills(&roots, preferred_area.as_deref(), state_dir.as_deref());
                let found = scanned
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(&skill_name))
                    .map(|s| (s.name.clone(), s.skill_file.clone()));
                match found {
                    Some((canonical, path)) => (canonical, Some(path), Some(scanned)),
                    None => (skill_name.clone(), None, Some(scanned)),
                }
            };
            let loaded = match skill_file {
                Some(path) => load_skill_instruction(&resolved_name, &path, state_dir.as_deref()),
                None => Err(SkillUnavailableReason::NotFound(resolved_name.clone())),
            };
            (loaded, refreshed)
        });

        cx.spawn(async move |app, cx| {
            let (loaded_res, refreshed) = work.await;
            let _ = app.update(cx, |app, cx| {
                if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str())
                    || app.staff.ws.slash.conversation_epoch != epoch
                {
                    return;
                }
                if let Some(skills) = refreshed {
                    app.staff.ws.slash.menu.skills = skills;
                    app.staff.ws.slash.menu.skills_loaded_at = Some(Instant::now());
                }
                let loaded = match loaded_res {
                    Ok(loaded) => loaded,
                    Err(err) => {
                        app.staff.error = Some(localize_skill_unavailable(&err));
                        cx.notify();
                        return;
                    }
                };
                let visible_text = if user_prompt.is_empty() {
                    format!("/{}", loaded.name)
                } else {
                    format!("/{} {}", loaded.name, user_prompt)
                };
                let outgoing = match super::images::staff_outgoing(&visible_text, &app.staff.images)
                {
                    Ok((combined, _)) => combined,
                    Err(err) => {
                        app.staff.error = Some(error_message(err.to_owned()));
                        cx.notify();
                        return;
                    }
                };
                app.staff.error = None;
                app.staff.images.clear();
                app.staff.ws.slash.selected_skill = None;
                app.staff.ws.slash.menu.close_immediate();
                app.staff.ws.slash.menu.dismissed_text = None;
                let attached_wish = app.staff.ws.attached_wish_id.take();
                let area_id = app
                    .staff
                    .ws
                    .composer_target_area_id
                    .clone()
                    .or_else(|| {
                        attached_wish
                            .as_deref()
                            .and_then(|id| app.staff.ws.wishes.iter().find(|w| w.id == id))
                            .and_then(|w| w.area_id.clone())
                    })
                    .or_else(|| app.staff.ws.project_pulse_filter.clone());
                let intent = Some(MessageIntent::InvokeSkill {
                    skill_name: loaded.name.clone(),
                    skill_path: loaded.skill_file.to_string_lossy().into_owned(),
                    wish_id: attached_wish,
                });
                if let Some(input) = app.staff.input.clone() {
                    let _ = weak_window.update(cx, |_, window, cx| {
                        input.update(cx, |s, cx| s.set_value("", window, cx));
                    });
                }
                app.send_workspace_staff_message(outgoing, intent, area_id, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
