//! 幕僚输入栏项目、模型与推理强度上弹菜单的状态控制、焦点恢复与键盘交互；
//! 运行时能力与偏好落盘经 `model_settings.rs` 约定接口调用。

mod menu;
pub(crate) mod state;

use super::*;
use gpui::{Div, FocusHandle, Focusable, KeyDownEvent, Stateful, Window};
use menu::PickerControlSpec;
use state::{
    checked_menu_index, effort_trigger_label, model_trigger_label, picker_palette,
    reconcile_effort_on_model_change, resolve_active_efforts, scroll_child_index,
    step_menu_highlight, ComposerPickerKind, FocusRestore,
};
use ui::i18n::text as t;

impl MultisoulApp {
    pub(in crate::app::staff) fn ensure_staff_model_picker_focus(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.staff.model_picker.project_trigger_focus.is_none() {
            self.staff.model_picker.project_trigger_focus = Some(cx.focus_handle().tab_stop(true));
            self.staff.model_picker.project_menu_focus = Some(cx.focus_handle().tab_stop(false));
        }
        if self.staff.model_picker.model_trigger_focus.is_none() {
            self.staff.model_picker.model_trigger_focus = Some(cx.focus_handle().tab_stop(true));
        }
        if self.staff.model_picker.effort_trigger_focus.is_none() {
            self.staff.model_picker.effort_trigger_focus = Some(cx.focus_handle().tab_stop(true));
        }
        if self.staff.model_picker.model_menu_focus.is_none() {
            self.staff.model_picker.model_menu_focus = Some(cx.focus_handle().tab_stop(false));
        }
        if self.staff.model_picker.effort_menu_focus.is_none() {
            self.staff.model_picker.effort_menu_focus = Some(cx.focus_handle().tab_stop(false));
        }
    }

    pub(super) fn picker_trigger_focus(&self, kind: ComposerPickerKind) -> Option<FocusHandle> {
        match kind {
            ComposerPickerKind::Project => self.staff.model_picker.project_trigger_focus.clone(),
            ComposerPickerKind::Model => self.staff.model_picker.model_trigger_focus.clone(),
            ComposerPickerKind::Effort => self.staff.model_picker.effort_trigger_focus.clone(),
        }
    }

    pub(super) fn picker_menu_focus(&self, kind: ComposerPickerKind) -> Option<FocusHandle> {
        match kind {
            ComposerPickerKind::Project => self.staff.model_picker.project_menu_focus.clone(),
            ComposerPickerKind::Model => self.staff.model_picker.model_menu_focus.clone(),
            ComposerPickerKind::Effort => self.staff.model_picker.effort_menu_focus.clone(),
        }
    }

    pub(super) fn capture_pre_picker_focus(&mut self, window: &Window, cx: &mut Context<Self>) {
        let on_any_menu = [
            self.staff.model_picker.project_menu_focus.as_ref(),
            self.staff.model_picker.model_menu_focus.as_ref(),
            self.staff.model_picker.effort_menu_focus.as_ref(),
        ]
        .into_iter()
        .flatten()
        .any(|handle| handle.contains_focused(window, cx));
        // 若正从已展开的另一菜单直接点击当前触发器，沿用其记录的 return_focus（例如输入框焦点）。
        self.staff.model_picker.pre_mouse_focus = if on_any_menu {
            self.staff.model_picker.return_focus.clone()
        } else {
            window.focused(cx)
        };
    }

    pub(crate) fn dismiss_staff_model_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.close_staff_model_menu(FocusRestore::Always, window, cx)
    }

    pub(super) fn open_staff_model_menu(
        &mut self,
        kind: ComposerPickerKind,
        from_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_staff_model_picker_focus(cx);
        self.staff.ws.slash.menu.close_immediate();
        let options = self.staff_model_options(cx);
        let (sel_model, sel_effort) = self.staff_model_selection(cx);
        let efforts = resolve_active_efforts(&options, sel_model.as_deref());
        if kind == ComposerPickerKind::Effort && efforts.is_empty() {
            return;
        }
        let trigger = self.picker_trigger_focus(kind);
        let input_focus = self.staff.input.as_ref().map(|inp| inp.focus_handle(cx));
        let pre_focus = self
            .staff
            .model_picker
            .pre_mouse_focus
            .take()
            .or_else(|| window.focused(cx));
        let return_focus =
            if from_keyboard || trigger.as_ref().is_some_and(|h| h.is_focused(window)) {
                trigger
            } else if pre_focus.is_some() && pre_focus == input_focus {
                input_focus
            } else {
                trigger.or(pre_focus)
            };
        let checked_ix = match kind {
            ComposerPickerKind::Project => checked_menu_index(
                &self.composer_project_options(cx),
                self.composer_project_id(),
            ),
            ComposerPickerKind::Model => {
                let pairs: Vec<(String, String)> = options
                    .iter()
                    .map(|(id, name, _)| (id.clone(), name.clone()))
                    .collect();
                checked_menu_index(&pairs, sel_model.as_deref())
            }
            ComposerPickerKind::Effort => checked_menu_index(efforts, sel_effort.as_deref()),
        };
        self.staff.model_picker.open = Some(kind);
        self.staff.model_picker.highlighted = Some(checked_ix);
        self.staff.model_picker.return_focus = return_focus;
        self.staff
            .model_picker
            .scroll
            .scroll_to_item(scroll_child_index(checked_ix));
        if let Some(menu_focus) = self.picker_menu_focus(kind) {
            menu_focus.focus(window, cx);
        }
        self.notify_staff(cx);
    }

    pub(super) fn close_staff_model_menu(
        &mut self,
        restore: FocusRestore,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(prev_kind) = self.staff.model_picker.open.take() else {
            return false;
        };
        self.staff.model_picker.highlighted = None;
        let saved_return = self.staff.model_picker.return_focus.take();
        let should_restore = match restore {
            FocusRestore::Always => true,
            FocusRestore::IfMenuOrNone => {
                let on_menu = self
                    .picker_menu_focus(prev_kind)
                    .is_some_and(|h| h.contains_focused(window, cx));
                on_menu || window.focused(cx).is_none()
            }
        };
        if should_restore {
            let options = self.staff_model_options(cx);
            let (sel_model, _) = self.staff_model_selection(cx);
            let effort_visible = !resolve_active_efforts(&options, sel_model.as_deref()).is_empty();
            let effort_focus = self.staff.model_picker.effort_trigger_focus.as_ref();
            let target = saved_return
                .filter(|handle| effort_visible || effort_focus != Some(handle))
                .or_else(|| {
                    if prev_kind == ComposerPickerKind::Effort && !effort_visible {
                        self.staff.model_picker.model_trigger_focus.clone()
                    } else {
                        self.picker_trigger_focus(prev_kind)
                    }
                })
                .or_else(|| self.staff.model_picker.model_trigger_focus.clone());
            if let Some(handle) = target {
                handle.focus(window, cx);
            }
        }
        self.notify_staff(cx);
        true
    }

    pub(super) fn select_staff_model_value(
        &mut self,
        kind: ComposerPickerKind,
        value: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = self.staff_model_options(cx);
        let (cur_model, cur_effort) = self.staff_model_selection(cx);
        match kind {
            ComposerPickerKind::Project => self.staff.ws.composer_target_area_id = value,
            ComposerPickerKind::Model => {
                let next_effort = reconcile_effort_on_model_change(
                    &options,
                    value.as_deref(),
                    cur_effort.as_deref(),
                );
                self.set_staff_model_selection(value, next_effort, cx);
            }
            ComposerPickerKind::Effort => {
                self.set_staff_model_selection(cur_model, value, cx);
            }
        }
        self.close_staff_model_menu(FocusRestore::Always, window, cx);
    }

    pub(super) fn handle_picker_menu_key_down(
        &mut self,
        kind: ComposerPickerKind,
        item_values: &[Option<String>],
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item_count = item_values.len();
        let clamped_current = self
            .staff
            .model_picker
            .highlighted
            .filter(|&ix| ix < item_count);
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        match key {
            "escape" if !mods.modified() => {
                self.close_staff_model_menu(FocusRestore::Always, window, cx);
                cx.stop_propagation();
            }
            "tab" => {
                self.close_staff_model_menu(FocusRestore::Always, window, cx);
                cx.stop_propagation();
            }
            "down" if !mods.modified() => {
                let next = step_menu_highlight(clamped_current, item_count, 1);
                self.staff.model_picker.highlighted = next;
                if let Some(ix) = next {
                    self.staff
                        .model_picker
                        .scroll
                        .scroll_to_item(scroll_child_index(ix));
                }
                self.notify_staff(cx);
                cx.stop_propagation();
            }
            "up" if !mods.modified() => {
                let next = step_menu_highlight(clamped_current, item_count, -1);
                self.staff.model_picker.highlighted = next;
                if let Some(ix) = next {
                    self.staff
                        .model_picker
                        .scroll
                        .scroll_to_item(scroll_child_index(ix));
                }
                self.notify_staff(cx);
                cx.stop_propagation();
            }
            "home" if !mods.modified() && item_count > 0 => {
                self.staff.model_picker.highlighted = Some(0);
                self.staff.model_picker.scroll.scroll_to_item(0);
                self.notify_staff(cx);
                cx.stop_propagation();
            }
            "end" if !mods.modified() && item_count > 0 => {
                let last = item_count - 1;
                self.staff.model_picker.highlighted = Some(last);
                self.staff
                    .model_picker
                    .scroll
                    .scroll_to_item(scroll_child_index(last));
                self.notify_staff(cx);
                cx.stop_propagation();
            }
            "enter" | "space" if !mods.modified() => {
                if let Some(ix) = clamped_current {
                    if let Some(value) = item_values.get(ix).cloned() {
                        self.select_staff_model_value(kind, value, window, cx);
                    }
                }
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn composer_project_id(&self) -> Option<&str> {
        self.staff.ws.composer_target_area_id.as_deref().or(self
            .staff
            .ws
            .project_pulse_filter
            .as_deref())
    }

    fn composer_project_options(&self, cx: &gpui::App) -> Vec<(String, String)> {
        self.workspace_projects_summary(cx)
            .into_iter()
            .map(|p| (p.area_id, p.name))
            .collect()
    }

    pub(super) fn composer_project_menu(
        &mut self,
        chat_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let items = self.composer_project_options(cx);
        if items.is_empty() {
            if self.staff.model_picker.open == Some(ComposerPickerKind::Project) {
                self.close_staff_model_menu(FocusRestore::IfMenuOrNone, window, cx);
            }
            return None;
        }
        let current = items
            .iter()
            .find(|(id, _)| Some(id.as_str()) == self.composer_project_id());
        let automatic = t("staff.composer.auto_project");
        let title = t("staff.map.dispatch_project");
        Some(self.render_picker_control(
            PickerControlSpec {
                kind: ComposerPickerKind::Project,
                label: current.map_or_else(|| automatic.to_owned(), |(_, name)| name.clone()),
                default_label: automatic.to_owned(),
                default_hint: String::new(),
                menu_title: title.to_owned(),
                tooltip_prefix: title.to_owned(),
                empty_hint: None,
                selected_id: current.map(|(id, _)| id.clone()),
                items,
                label_max_w: if chat_width < 520. { 92. } else { 132. },
                menu_max_w: 288.,
            },
            picker_palette(self.staff_theme()),
            window,
            cx,
        ))
    }

    /// 渲染幕僚输入栏底部的模型与推理强度两个紧凑上弹菜单（不支持强度时自动隐藏第二个菜单）。
    pub(in crate::app::staff) fn render_staff_model_controls(
        &mut self,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        self.ensure_staff_model_picker_focus(cx);
        if self.settings_panel.open && self.staff.model_picker.open.is_some() {
            self.staff.model_picker.close_immediate();
        }
        let options = self.staff_model_options(cx);
        let (sel_model, sel_effort) = self.staff_model_selection(cx);
        let efforts: Vec<(String, String)> =
            resolve_active_efforts(&options, sel_model.as_deref()).to_vec();
        if efforts.is_empty() && self.staff.model_picker.open == Some(ComposerPickerKind::Effort) {
            self.close_staff_model_menu(FocusRestore::IfMenuOrNone, window, cx);
        }
        let palette = picker_palette(self.staff_theme());
        let model_items: Vec<(String, String)> = options
            .iter()
            .map(|(id, name, _)| (id.clone(), name.clone()))
            .collect();
        let model_label =
            model_trigger_label(&options, sel_model.as_deref(), t("staff.model_default"));
        let model_pill = self.render_picker_control(
            PickerControlSpec {
                kind: ComposerPickerKind::Model,
                label: model_label,
                default_label: t("staff.model_default").to_owned(),
                default_hint: t("staff.composer.model_default_hint").to_owned(),
                menu_title: t("staff.composer.model_menu_title").to_owned(),
                tooltip_prefix: t("staff.composer.model_picker_tip").to_owned(),
                empty_hint: Some(t("staff.composer.models_empty").to_owned()),
                selected_id: sel_model,
                items: model_items,
                label_max_w: if compact { 70.0 } else { 128.0 },
                menu_max_w: 272.0,
            },
            palette,
            window,
            cx,
        );
        let effort_pill = (!efforts.is_empty()).then(|| {
            let effort_label = effort_trigger_label(
                &efforts,
                sel_effort.as_deref(),
                t("staff.composer.effort_default"),
            );
            self.render_picker_control(
                PickerControlSpec {
                    kind: ComposerPickerKind::Effort,
                    label: effort_label,
                    default_label: t("staff.composer.effort_default").to_owned(),
                    default_hint: t("staff.composer.effort_default_hint").to_owned(),
                    menu_title: t("staff.composer.effort_menu_title").to_owned(),
                    tooltip_prefix: t("staff.composer.effort_picker_tip").to_owned(),
                    empty_hint: None,
                    selected_id: sel_effort,
                    items: efforts,
                    label_max_w: if compact { 56.0 } else { 88.0 },
                    menu_max_w: 216.0,
                },
                palette,
                window,
                cx,
            )
        });
        let mut controls = Vec::with_capacity(2);
        controls.push(model_pill);
        if let Some(effort_pill) = effort_pill {
            controls.push(effort_pill);
        }
        controls
    }
}
