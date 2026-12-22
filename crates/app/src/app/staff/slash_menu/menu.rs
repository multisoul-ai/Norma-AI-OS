//! 幕僚斜杠技能菜单浮层与已选技能胶囊 UI（遵循 Material 菜单密度与主题交互态对比度规范）。

use super::super::composer_model_picker::state::{picker_palette, ComposerPickerPalette};
use super::*;
use brain::skills::{SkillScope, SlashCandidate};
use gpui::{div, prelude::*, px, rgba, Anchor, Div, MouseButton, SharedString, Stateful, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    IconName, Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(in crate::app::staff) fn render_selected_skill_chip(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let skill = self.staff.ws.slash.selected_skill.as_ref()?;
        let label = tf(
            "staff.skills.selected_chip",
            &[
                ("name", skill.name.clone()),
                ("scope", skill.scope_label.clone()),
            ],
        );
        Some(
            div().flex().min_w_0().px(px(4.)).child(
                div()
                    .id("staff-selected-skill-chip")
                    .debug_selector(|| "staff-selected-skill-chip".into())
                    .flex()
                    .items_center()
                    .min_w_0()
                    .max_w_full()
                    .gap(px(6.))
                    .pl(px(9.))
                    .pr(px(3.))
                    .py(px(2.))
                    .rounded(px(8.))
                    .bg(rgba(self.staff_selected_bg()))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_medium()
                            .text_color(rgba(self.staff_theme().accent))
                            .child(label),
                    )
                    .child(
                        Button::new("staff-clear-selected-skill")
                            .debug_selector(|| "staff-clear-selected-skill".into())
                            .custom(self.staff_link_style(cx))
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::Close)
                            .map(self.composer_hint(t("staff.skills.remove_selected")))
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.staff.ws.slash.selected_skill = None;
                                if let Some(input) = app.staff.input.as_ref() {
                                    input.focus_handle(cx).focus(window, cx);
                                }
                                cx.notify();
                            })),
                    ),
            ),
        )
    }

    pub(in crate::app::staff) fn render_staff_slash_menu(
        &self,
        chat_width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if self.desktop_workspace.active_id.is_none() || !self.staff.ws.slash.menu.open {
            return None;
        }
        let palette = picker_palette(self.staff_theme());
        let candidates = self.slash_filtered_candidates();
        let viewport = window.viewport_size();
        let menu_w =
            px((chat_width - 40.).clamp(240., 440.)).min((viewport.width - px(24.)).max(px(220.)));
        let max_list_h = (viewport.height * 0.36).clamp(px(120.), px(260.));
        let highlighted = self.staff.ws.slash.menu.highlighted;

        let mut list = div()
            .id("staff-slash-list")
            .w_full()
            .max_h(max_list_h)
            .overflow_y_scroll()
            .track_scroll(&self.staff.ws.slash.menu.scroll)
            .flex()
            .flex_col()
            .gap(px(2.));

        if candidates.is_empty() {
            let empty_key = if self.staff.ws.slash.menu.skills_loading {
                "staff.skills.loading"
            } else {
                "staff.skills.empty"
            };
            list = list.child(
                div()
                    .debug_selector(|| "staff-slash-empty".into())
                    .w_full()
                    .min_w_0()
                    .px(px(10.))
                    .py(px(10.))
                    .whitespace_normal()
                    .text_size(px(12.))
                    .line_height(gpui::relative(1.4))
                    .text_color(rgba(palette.item_muted_fg))
                    .child(t(empty_key)),
            );
        } else {
            for (idx, candidate) in candidates.iter().enumerate() {
                list = list.child(self.render_slash_candidate_row(
                    idx,
                    candidate,
                    highlighted == Some(idx),
                    palette,
                    cx,
                ));
            }
        }

        let panel = div()
            .id("staff-slash-menu")
            .debug_selector(|| "staff-slash-menu".into())
            .w(menu_w)
            .p(px(6.))
            .rounded(px(12.))
            .bg(rgba(palette.menu_surface))
            .border_1()
            .border_color(rgba(palette.menu_border))
            .shadow_md()
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                app.dismiss_staff_slash_menu(cx);
            }))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .px(px(8.))
                    .pt(px(2.))
                    .pb(px(4.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_medium()
                            .text_color(rgba(palette.item_muted_fg))
                            .child(t("staff.skills.menu_title")),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgba(palette.item_muted_fg))
                            .child(t("staff.skills.menu_hint")),
                    ),
            )
            .child(div().h(px(1.)).mx(px(6.)).bg(rgba(palette.separator)))
            .child(list);

        Some(
            div()
                .absolute()
                .left_0()
                .top(px(-8.))
                .size(px(0.))
                .child(gpui::deferred(
                    gpui::anchored()
                        .anchor(Anchor::BottomLeft)
                        .snap_to_window_with_margin(px(8.))
                        .child(panel),
                ))
                .into_any_element(),
        )
    }

    fn render_slash_candidate_row(
        &self,
        row_index: usize,
        candidate: &SlashCandidate,
        highlighted: bool,
        palette: ComposerPickerPalette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let (row_id, title, badge, badge_bg, badge_fg, subtitle) = match candidate {
            SlashCandidate::ClearCommand => (
                "staff-slash-item-clear".to_owned(),
                "/clear".to_owned(),
                t("staff.skills.badge_command").to_owned(),
                with_alpha(theme.accent_warm, 28),
                theme.accent_warm,
                t("staff.clear.menu_desc").to_owned(),
            ),
            SlashCandidate::Skill(skill) => {
                let (badge, bg, fg) = match &skill.scope {
                    SkillScope::Project { project_name, .. } => (
                        project_name.clone(),
                        with_alpha(theme.accent, 26),
                        theme.accent,
                    ),
                    SkillScope::Global => (
                        t("staff.skills.scope_global").to_owned(),
                        self.staff_field(),
                        palette.item_muted_fg,
                    ),
                };
                (
                    format!("staff-slash-item-{}", skill.name),
                    format!("/{}", skill.name),
                    badge,
                    bg,
                    fg,
                    skill.description.clone(),
                )
            }
        };

        let rest_bg = if highlighted {
            palette.item_hover_bg
        } else {
            palette.item_rest_bg
        };
        let selector = row_id.clone();
        let click_candidate = candidate.clone();
        div()
            .id(SharedString::from(row_id))
            .debug_selector(move || selector.clone())
            .cursor_pointer()
            .flex_none()
            .w_full()
            .min_w_0()
            .min_h(px(44.))
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgba(if highlighted {
                palette.item_highlight_border
            } else {
                0x0000_0000
            }))
            .bg(rgba(rest_bg))
            .hover(move |s| s.bg(rgba(palette.item_hover_bg)))
            .active(move |s| s.bg(rgba(palette.item_pressed_bg)))
            .on_hover(cx.listener(move |app, hovered: &bool, window, cx| {
                if *hovered {
                    if app.staff.ws.slash.menu.highlighted != Some(row_index) {
                        app.staff.ws.slash.menu.highlighted = Some(row_index);
                        app.notify_staff(cx);
                    }
                } else if app.staff.ws.slash.menu.highlighted == Some(row_index)
                    && !window.last_input_was_keyboard()
                {
                    app.staff.ws.slash.menu.highlighted = None;
                    app.notify_staff(cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                app.apply_slash_candidate(click_candidate.clone(), window, cx);
            }))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_medium()
                            .text_color(rgba(palette.item_fg))
                            .child(title),
                    )
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(140.))
                            .truncate()
                            .px(px(6.))
                            .py(px(1.5))
                            .rounded(px(5.))
                            .bg(rgba(badge_bg))
                            .text_size(px(10.))
                            .font_medium()
                            .text_color(rgba(badge_fg))
                            .child(badge),
                    ),
            )
            .when(!subtitle.is_empty(), |col| {
                col.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.))
                        .line_height(gpui::relative(1.3))
                        .text_color(rgba(palette.item_muted_fg))
                        .child(subtitle),
                )
            })
    }
}
