//! 幕僚输入栏模型与推理强度选择器的纯状态、主题色组与选项联动规则。

use super::super::appearance::blend_rgb;
use gpui::{FocusHandle, ScrollHandle};
use ui::icons::with_alpha;

/// 运行时接口返回的单条模型能力：`(model_id, model_name, Vec<(effort_id, effort_name)>)`。
pub(crate) type StaffModelOption = (String, String, Vec<(String, String)>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ComposerPickerKind {
    Model,
    Effort,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FocusRestore {
    Always,
    IfMenuOrNone,
}

#[derive(Default)]
pub(crate) struct ComposerModelPickerState {
    pub open: Option<ComposerPickerKind>,
    pub highlighted: Option<usize>,
    pub model_trigger_focus: Option<FocusHandle>,
    pub effort_trigger_focus: Option<FocusHandle>,
    pub model_menu_focus: Option<FocusHandle>,
    pub effort_menu_focus: Option<FocusHandle>,
    pub return_focus: Option<FocusHandle>,
    /// 鼠标按下触发器前在捕获阶段记录的焦点，防止 `BasePopover` 抢先移焦掩盖输入框焦点。
    pub pre_mouse_focus: Option<FocusHandle>,
    pub scroll: ScrollHandle,
}

impl ComposerModelPickerState {
    pub(crate) fn close_immediate(&mut self) {
        self.open = None;
        self.highlighted = None;
        self.return_focus = None;
        self.pre_mouse_focus = None;
    }
}

/// 触发器与上弹菜单各交互态色组（支持浅色及全部深色主题，保证每态可辨识）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ComposerPickerPalette {
    pub trigger_rest_bg: u32,
    pub trigger_hover_bg: u32,
    pub trigger_active_bg: u32,
    pub trigger_border: u32,
    pub trigger_fg: u32,
    pub trigger_customized_bg: u32,
    pub trigger_customized_hover_bg: u32,
    pub trigger_customized_active_bg: u32,
    pub trigger_customized_border: u32,
    pub trigger_customized_fg: u32,
    pub focus_ring: u32,
    pub menu_surface: u32,
    pub menu_border: u32,
    pub item_rest_bg: u32,
    pub item_hover_bg: u32,
    pub item_pressed_bg: u32,
    pub item_checked_bg: u32,
    pub item_checked_hover_bg: u32,
    pub item_checked_pressed_bg: u32,
    pub item_highlight_border: u32,
    pub item_fg: u32,
    pub item_muted_fg: u32,
    pub item_check_fg: u32,
    pub separator: u32,
}

pub(crate) fn picker_palette(theme: ui::Theme) -> ComposerPickerPalette {
    let light = theme.is_light();
    let menu_surface = if light {
        0xffff_ffff
    } else {
        blend_rgb(theme.panel_high, theme.text_primary, 0.08)
    };
    ComposerPickerPalette {
        trigger_rest_bg: with_alpha(theme.text_primary, if light { 12 } else { 14 }),
        trigger_hover_bg: with_alpha(theme.text_primary, if light { 24 } else { 28 }),
        trigger_active_bg: with_alpha(theme.text_primary, if light { 40 } else { 46 }),
        trigger_border: with_alpha(theme.text_primary, if light { 32 } else { 36 }),
        trigger_fg: theme.text_primary,
        trigger_customized_bg: with_alpha(theme.accent, if light { 24 } else { 34 }),
        trigger_customized_hover_bg: with_alpha(theme.accent, if light { 40 } else { 52 }),
        trigger_customized_active_bg: with_alpha(theme.accent, if light { 58 } else { 74 }),
        trigger_customized_border: with_alpha(theme.accent, if light { 116 } else { 132 }),
        trigger_customized_fg: theme.accent,
        focus_ring: theme.accent,
        menu_surface,
        menu_border: with_alpha(theme.text_primary, if light { 38 } else { 46 }),
        item_rest_bg: 0x0000_0000,
        item_hover_bg: with_alpha(theme.text_primary, if light { 18 } else { 24 }),
        item_pressed_bg: with_alpha(theme.text_primary, if light { 34 } else { 42 }),
        item_checked_bg: with_alpha(theme.accent, if light { 20 } else { 28 }),
        item_checked_hover_bg: with_alpha(theme.accent, if light { 36 } else { 48 }),
        item_checked_pressed_bg: with_alpha(theme.accent, if light { 54 } else { 72 }),
        item_highlight_border: with_alpha(theme.accent, if light { 92 } else { 112 }),
        item_fg: theme.text_primary,
        item_muted_fg: theme.text_secondary,
        item_check_fg: theme.accent,
        separator: with_alpha(theme.text_primary, if light { 24 } else { 28 }),
    }
}

/// 解析当前模型对应的可用推理强度档位；模型无匹配或不支持时返回空切片以隐藏强度菜单。
pub(crate) fn resolve_active_efforts<'a>(
    options: &'a [StaffModelOption],
    selected_model: Option<&str>,
) -> &'a [(String, String)] {
    match selected_model {
        Some(model_id) => options
            .iter()
            .find(|(id, _, _)| id == model_id)
            .map_or(&[], |(_, _, efforts)| efforts.as_slice()),
        None => options
            .first()
            .map_or(&[], |(_, _, efforts)| efforts.as_slice()),
    }
}

/// 切换模型后联动校准推理强度：新模型不支持或不含旧档位时自动回到默认（`None`）。
pub(crate) fn reconcile_effort_on_model_change(
    options: &[StaffModelOption],
    next_model: Option<&str>,
    current_effort: Option<&str>,
) -> Option<String> {
    let next_efforts = resolve_active_efforts(options, next_model);
    let current = current_effort?;
    next_efforts
        .iter()
        .any(|(id, _)| id == current)
        .then(|| current.to_owned())
}

pub(crate) fn model_trigger_label(
    options: &[StaffModelOption],
    selected_model: Option<&str>,
    default_label: &str,
) -> String {
    match selected_model {
        None => default_label.to_owned(),
        Some(id) => options
            .iter()
            .find(|(m, _, _)| m == id)
            .map_or_else(|| id.to_owned(), |(_, name, _)| name.clone()),
    }
}

pub(crate) fn effort_trigger_label(
    efforts: &[(String, String)],
    selected_effort: Option<&str>,
    default_label: &str,
) -> String {
    match selected_effort {
        None => default_label.to_owned(),
        Some(id) => efforts
            .iter()
            .find(|(e, _)| e == id)
            .map_or_else(|| id.to_owned(), |(_, name)| name.clone()),
    }
}

/// 第 0 项固定为「默认」，`1..=N` 对应 `items`。
pub(crate) fn checked_menu_index(items: &[(String, String)], selected: Option<&str>) -> usize {
    match selected {
        None => 0,
        Some(id) => items
            .iter()
            .position(|(item_id, _)| item_id == id)
            .map_or(0, |ix| ix + 1),
    }
}

pub(crate) fn step_menu_highlight(
    current: Option<usize>,
    count: usize,
    delta: isize,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match current {
        None => Some(if delta < 0 { count - 1 } else { 0 }),
        Some(ix) => Some(((ix as isize + delta).rem_euclid(count as isize)) as usize),
    }
}

pub(crate) fn scroll_child_index(item_index: usize) -> usize {
    if item_index == 0 {
        0
    } else {
        item_index + 1
    }
}
