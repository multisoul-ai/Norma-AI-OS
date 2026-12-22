//! 项目、模型与推理强度上弹菜单的触发器、浮层表面与可折行菜单行渲染。

use super::state::{ComposerPickerKind, ComposerPickerPalette, FocusRestore};
use crate::app::MultisoulApp;
use gpui::{
    div, prelude::*, px, rgba, Anchor, App, Context, Div, KeyDownEvent, MouseButton, RenderOnce,
    SharedString, Stateful, Window,
};
use ui::component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    popover::Popover,
    Icon, IconName, Selectable, Sizable, StyledExt,
};

#[derive(IntoElement)]
struct PickerTriggerElement {
    button: Button,
}

impl Selectable for PickerTriggerElement {
    fn selected(mut self, selected: bool) -> Self {
        self.button = self.button.selected(selected);
        self
    }

    fn is_selected(&self) -> bool {
        self.button.is_selected()
    }
}

impl RenderOnce for PickerTriggerElement {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.button
    }
}

pub(super) struct PickerControlSpec {
    pub kind: ComposerPickerKind,
    pub label: String,
    pub default_label: String,
    pub default_hint: String,
    pub menu_title: String,
    pub tooltip_prefix: String,
    pub empty_hint: Option<String>,
    pub selected_id: Option<String>,
    pub items: Vec<(String, String)>,
    pub label_max_w: f32,
    pub menu_max_w: f32,
}

struct PickerRowSpec<'a> {
    kind: ComposerPickerKind,
    row_index: usize,
    target_id: Option<String>,
    label: &'a str,
    subtitle: Option<&'a str>,
    checked: bool,
}

impl MultisoulApp {
    pub(super) fn render_picker_control(
        &self,
        spec: PickerControlSpec,
        palette: ComposerPickerPalette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let kind = spec.kind;
        let is_open = self.staff.model_picker.open == Some(kind);
        let trigger_focus = self
            .picker_trigger_focus(kind)
            .expect("picker trigger focus initialized");
        let menu_focus = self
            .picker_menu_focus(kind)
            .expect("picker menu focus initialized");
        let focused = trigger_focus.is_focused(window);
        let trigger_focus_key = trigger_focus.clone();
        let (wrap_id, popover_id, btn_id, menu_id) = match kind {
            ComposerPickerKind::Project => (
                "staff-composer-project-wrap",
                "staff-composer-project-popover",
                "staff-composer-target-project",
                "staff-composer-project-menu",
            ),
            ComposerPickerKind::Model => (
                "staff-composer-model-wrap",
                "staff-composer-model-popover",
                "staff-composer-model-trigger",
                "staff-composer-model-menu",
            ),
            ComposerPickerKind::Effort => (
                "staff-composer-effort-wrap",
                "staff-composer-effort-popover",
                "staff-composer-effort-trigger",
                "staff-composer-effort-menu",
            ),
        };
        let variant = if is_open {
            ButtonCustomVariant::new(cx)
                .color(rgba(palette.trigger_customized_bg).into())
                .foreground(rgba(palette.trigger_customized_fg).into())
                .hover(rgba(palette.trigger_customized_hover_bg).into())
                .active(rgba(palette.trigger_customized_active_bg).into())
        } else {
            ButtonCustomVariant::new(cx)
                .color(rgba(palette.trigger_rest_bg).into())
                .foreground(
                    rgba(if kind == ComposerPickerKind::Effort {
                        palette.item_muted_fg
                    } else {
                        palette.trigger_fg
                    })
                    .into(),
                )
                .hover(rgba(palette.trigger_hover_bg).into())
                .active(rgba(palette.trigger_active_bg).into())
        };
        let tooltip = format!("{} · {}", spec.tooltip_prefix, spec.label);
        let viewport = window.viewport_size();
        let menu_w = px(spec.menu_max_w).min((viewport.width - px(24.)).max(px(164.)));
        let max_list_h = (viewport.height * 0.42).clamp(px(120.), px(280.));
        let menu_content = is_open
            .then(|| self.render_picker_menu_body(menu_id, &spec, palette, menu_w, max_list_h, cx));
        let app_toggle = cx.weak_entity();
        let project_dot = (kind == ComposerPickerKind::Project)
            .then(|| {
                spec.items
                    .iter()
                    .position(|(id, _)| Some(id) == spec.selected_id.as_ref())
            })
            .flatten()
            .map(|ix| super::super::appearance::project_dot_color(self.staff_theme(), ix));
        let label_text = spec.label;
        let caret = Icon::new(if is_open {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        })
        .size(px(10.))
        .flex_shrink_0();

        div()
            .id(wrap_id)
            .debug_selector(move || wrap_id.into())
            .rounded(px(9.))
            .border_1()
            .border_color(rgba(if focused {
                palette.focus_ring
            } else {
                0x0000_0000
            }))
            .capture_any_mouse_down(cx.listener(|app, _, window, cx| {
                app.capture_pre_picker_focus(window, cx);
            }))
            .on_key_down(cx.listener(move |app, event: &KeyDownEvent, window, cx| {
                if app.staff.model_picker.open.is_none()
                    && trigger_focus_key.is_focused(window)
                    && !event.keystroke.modifiers.modified()
                    && matches!(
                        event.keystroke.key.as_str(),
                        "enter" | "space" | "up" | "down"
                    )
                {
                    app.open_staff_model_menu(kind, true, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                Popover::new(popover_id)
                    .anchor(if kind == ComposerPickerKind::Project {
                        Anchor::BottomLeft
                    } else {
                        Anchor::BottomRight
                    })
                    .offset(px(6.))
                    .open(is_open)
                    .track_focus(&menu_focus)
                    .appearance(false)
                    .overlay_closable(true)
                    .on_open_change(move |next_open, window, cx| {
                        let _ = app_toggle.update(cx, |app, cx| {
                            if *next_open {
                                app.open_staff_model_menu(kind, false, window, cx);
                            } else if app.staff.model_picker.open == Some(kind) {
                                app.close_staff_model_menu(FocusRestore::IfMenuOrNone, window, cx);
                            }
                        });
                    })
                    .trigger(PickerTriggerElement {
                        button: Button::new(btn_id)
                            .debug_selector(move || btn_id.into())
                            .custom(variant)
                            .cursor_pointer()
                            .track_focus(&trigger_focus)
                            .tab_stop(true)
                            .xsmall()
                            .h(px(28.))
                            .px(px(5.))
                            .rounded(px(8.))
                            .aria_expanded(is_open)
                            .when(!is_open, |button| {
                                button.map(self.composer_hint(spec.tooltip_prefix))
                            })
                            .accessibility_label(tooltip)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.))
                                    .min_w_0()
                                    .when_some(project_dot, |row, color| {
                                        row.child(
                                            div()
                                                .size(px(6.))
                                                .flex_none()
                                                .rounded_full()
                                                .bg(rgba(color)),
                                        )
                                    })
                                    .child(
                                        div()
                                            .max_w(px(spec.label_max_w))
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(12.5))
                                            .child(label_text),
                                    )
                                    .child(caret),
                            ),
                    })
                    .children(menu_content),
            )
    }

    fn render_picker_menu_body(
        &self,
        menu_id: &'static str,
        spec: &PickerControlSpec,
        palette: ComposerPickerPalette,
        menu_w: gpui::Pixels,
        max_list_h: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let kind = spec.kind;
        let menu_focus = self
            .picker_menu_focus(kind)
            .expect("picker menu focus initialized");
        let mut item_values: Vec<Option<String>> = Vec::with_capacity(1 + spec.items.len());
        item_values.push(None);
        item_values.extend(spec.items.iter().map(|(id, _)| Some(id.clone())));
        let list_id = match kind {
            ComposerPickerKind::Project => "staff-composer-project-list",
            ComposerPickerKind::Model => "staff-composer-model-list",
            ComposerPickerKind::Effort => "staff-composer-effort-list",
        };
        let mut list = div()
            .id(list_id)
            .w_full()
            .max_h(max_list_h)
            .overflow_y_scroll()
            .track_scroll(&self.staff.model_picker.scroll)
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(self.render_picker_menu_row(
                PickerRowSpec {
                    kind,
                    row_index: 0,
                    target_id: None,
                    label: &spec.default_label,
                    subtitle: (!spec.default_hint.is_empty()).then_some(spec.default_hint.as_str()),
                    checked: spec.selected_id.is_none(),
                },
                palette,
                cx,
            ))
            .child(
                div()
                    .h(px(1.))
                    .flex_none()
                    .mx(px(6.))
                    .my(px(3.))
                    .bg(rgba(palette.separator)),
            );
        if spec.items.is_empty() {
            if let Some(empty_hint) = &spec.empty_hint {
                list = list.child(
                    div()
                        .debug_selector(|| "staff-composer-model-empty".into())
                        .w_full()
                        .min_w_0()
                        .px(px(8.))
                        .py(px(6.))
                        .whitespace_normal()
                        .text_size(px(11.5))
                        .line_height(gpui::relative(1.35))
                        .text_color(rgba(palette.item_muted_fg))
                        .child(empty_hint.clone()),
                );
            }
        } else {
            for (idx, (id, name)) in spec.items.iter().enumerate() {
                list = list.child(self.render_picker_menu_row(
                    PickerRowSpec {
                        kind,
                        row_index: idx + 1,
                        target_id: Some(id.clone()),
                        label: name,
                        subtitle: None,
                        checked: spec.selected_id.as_deref() == Some(id.as_str()),
                    },
                    palette,
                    cx,
                ));
            }
        }

        div()
            .id(menu_id)
            .debug_selector(move || menu_id.into())
            .track_focus(&menu_focus)
            .occlude()
            .w(menu_w)
            .rounded(px(12.))
            .bg(rgba(palette.menu_surface))
            .border_1()
            .border_color(rgba(palette.menu_border))
            .shadow_md()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |app, event: &KeyDownEvent, window, cx| {
                app.handle_picker_menu_key_down(kind, &item_values, event, window, cx);
            }))
            .child(
                div()
                    .px(px(8.))
                    .pt(px(2.))
                    .pb(px(4.))
                    .text_size(px(11.))
                    .font_medium()
                    .text_color(rgba(palette.item_muted_fg))
                    .child(spec.menu_title.clone()),
            )
            .child(list)
    }

    fn render_picker_menu_row(
        &self,
        row: PickerRowSpec<'_>,
        palette: ComposerPickerPalette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let kind = row.kind;
        let row_index = row.row_index;
        let checked = row.checked;
        let target_id = row.target_id;
        let highlighted = self.staff.model_picker.highlighted == Some(row_index);
        let rest_bg = match (highlighted, checked) {
            (true, true) => palette.item_checked_hover_bg,
            (true, false) => palette.item_hover_bg,
            (false, true) => palette.item_checked_bg,
            (false, false) => palette.item_rest_bg,
        };
        let hover_bg = if checked {
            palette.item_checked_hover_bg
        } else {
            palette.item_hover_bg
        };
        let pressed_bg = if checked {
            palette.item_checked_pressed_bg
        } else {
            palette.item_pressed_bg
        };
        let prefix = match kind {
            ComposerPickerKind::Project => "staff-project-item",
            ComposerPickerKind::Model => "staff-model-item",
            ComposerPickerKind::Effort => "staff-effort-item",
        };
        let row_id = SharedString::from(format!("{prefix}-{row_index}"));
        let row_sel = row_id.to_string();
        let check_sel = format!("{prefix}-check-{row_index}");
        let label_owned = row.label.to_owned();
        let subtitle_owned = row.subtitle.map(str::to_owned);

        div()
            .id(row_id)
            .debug_selector(move || row_sel.clone())
            .cursor_pointer()
            .flex_none()
            .w_full()
            .min_w_0()
            .min_h(px(34.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgba(if highlighted {
                palette.item_highlight_border
            } else {
                0x0000_0000
            }))
            .bg(rgba(rest_bg))
            .hover(move |s| s.bg(rgba(hover_bg)))
            .active(move |s| s.bg(rgba(pressed_bg)))
            .on_hover(cx.listener(move |app, hovered: &bool, window, cx| {
                if *hovered {
                    if app.staff.model_picker.highlighted != Some(row_index) {
                        app.staff.model_picker.highlighted = Some(row_index);
                        app.notify_staff(cx);
                    }
                } else if app.staff.model_picker.highlighted == Some(row_index)
                    && !window.last_input_was_keyboard()
                {
                    app.staff.model_picker.highlighted = None;
                    app.notify_staff(cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                app.select_staff_model_value(kind, target_id.clone(), window, cx);
            }))
            .flex()
            .items_start()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_x_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .whitespace_normal()
                            .text_size(px(12.5))
                            .line_height(gpui::relative(1.35))
                            .text_color(rgba(if checked {
                                palette.item_check_fg
                            } else {
                                palette.item_fg
                            }))
                            .when(checked, |d| d.font_medium())
                            .child(label_owned),
                    )
                    .when_some(subtitle_owned, |col, sub| {
                        col.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(px(11.))
                                .line_height(gpui::relative(1.3))
                                .text_color(rgba(palette.item_muted_fg))
                                .child(sub),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(16.))
                    .h(px(18.))
                    .mt(px(1.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |slot| {
                        slot.debug_selector(move || check_sel.clone()).child(
                            Icon::new(IconName::Check)
                                .size(px(13.))
                                .text_color(rgba(palette.item_check_fg)),
                        )
                    }),
            )
    }
}
