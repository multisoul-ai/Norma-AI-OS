//! 幕僚右栏：全局执行雷达、目标与决策详情、窄窗浮层抽屉。

use super::workspace_state::StaffRightTab;
use super::*;
use gpui::{div, prelude::*, px, rgba, Div, MouseButton, Stateful, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    IconName, Sizable, StyledExt,
};
use ui::i18n::text as t;
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_staff_right_pane(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let narrow = f32::from(window.viewport_size().width) < 1180.0;
        let has_map = self.staff.ws.focused_map().is_some();
        let tab = match self.staff.ws.right_tab {
            StaffRightTab::KnowledgeMap if !has_map && self.staff.ws.focused_wish().is_none() => {
                StaffRightTab::Radar
            }
            selected => selected,
        };
        let in_radar = tab == StaffRightTab::Radar;
        let empty =
            in_radar && self.staff.ws.wishes.is_empty() && !self.staff.ws.has_workspace_history();
        let delivery_preview = self.preview_delivery();
        let direct = delivery_preview.is_some();
        let preview =
            direct || (tab == StaffRightTab::Files && self.staff.matters.file_preview.is_some());
        let chat = tab == StaffRightTab::KnowledgeMap
            && !self.staff.matters.graph
            && self
                .staff
                .ws
                .focused_map()
                .and_then(|m| self.staff.ws.selected_node(m))
                .is_some();
        let nav = if preview {
            div().flex_1().flex().child(
                Button::new("file-return")
                    .icon(IconName::ArrowLeft)
                    .small()
                    .custom(self.staff_button_style(false, cx))
                    .label(t(if chat {
                        "staff.matter.back_thread"
                    } else if direct {
                        "staff.matter.back_delivery"
                    } else {
                        "staff.matter.back_files"
                    }))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if direct {
                            app.staff.matters.preview = None;
                            if narrow && !chat {
                                app.staff.ws.narrow_drawer_open = false;
                            }
                        } else {
                            app.staff.matters.file_preview = None;
                        }
                        cx.notify();
                    })),
            )
        } else if chat {
            div().flex_1().flex().child(
                Button::new("node-overview")
                    .icon(IconName::ArrowLeft)
                    .small()
                    .custom(self.staff_button_style(false, cx))
                    .label(t("staff.right.overview"))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.staff.ws.selected_node_id = None;
                        app.staff.matters.confirm = None;
                        app.staff.matters.thread = Default::default();
                        app.staff.ws.map_worker_input = None;
                        app.staff.matters.child = None;
                        cx.notify();
                    })),
            )
        } else if empty {
            div()
                .flex_1()
                .flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_semibold()
                        .child(t("staff.right.overview")),
                )
                .child(
                    Button::new("staff-back-to-canvas")
                        .debug_selector(|| "staff-back-to-canvas".into())
                        .small()
                        .custom(self.staff_button_style(false, cx))
                        .icon(IconName::ArrowLeft)
                        .label(t("staff.back_to_canvas"))
                        .on_click(
                            cx.listener(|app, _, window, cx| app.set_staff_mode(false, window, cx)),
                        ),
                )
        } else if in_radar {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex_none()
                        .font_semibold()
                        .text_size(px(14.))
                        .child(t("staff.radar.title")),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(rgba(theme.text_tertiary))
                        .child(t("staff.radar.hint")),
                )
        } else {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(4.))
                .when(has_map || tab == StaffRightTab::Decisions, |row| {
                    row.child(
                        div()
                            .p(px(2.))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .when(has_map, |seg| {
                                seg.child(self.right_tab_btn(
                                    StaffRightTab::KnowledgeMap,
                                    "staff-tab-map",
                                    t("staff.right.overview"),
                                    0,
                                    cx,
                                ))
                            })
                            .child(self.right_tab_btn(
                                StaffRightTab::Decisions,
                                "staff-tab-decisions",
                                t("staff.right.tab_decisions"),
                                0,
                                cx,
                            ))
                            .child(self.right_tab_btn(
                                StaffRightTab::Files,
                                "staff-tab-files",
                                t("staff.matter.files"),
                                0,
                                cx,
                            )),
                    )
                })
                .when(!has_map && tab != StaffRightTab::Decisions, |row| {
                    row.child(
                        div()
                            .text_color(rgba(theme.text_tertiary))
                            .text_size(px(11.5))
                            .child(t("staff.wishes.detail")),
                    )
                })
        };
        let header = div()
            .flex_none()
            .h(px(56.))
            .px(px(12.))
            .border_b_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(nav)
            .when(
                narrow || (tab == StaffRightTab::KnowledgeMap && has_map),
                |h| {
                    h.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .when(
                                !chat && !preview && tab == StaffRightTab::KnowledgeMap && has_map,
                                |row| {
                                    row.child(
                                        Button::new("staff-map-expand-btn")
                                            .debug_selector(|| "staff-map-expand-btn".into())
                                            .custom(self.staff_neutral_style(cx))
                                            .xsmall()
                                            .h(px(30.))
                                            .w(px(26.))
                                            .p(px(0.))
                                            .rounded(px(7.))
                                            .icon(IconName::Maximize)
                                            .tooltip(t("staff.map.expand_button"))
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.staff.ws.map_expanded = true;
                                                app.staff.ws.map_pan = (0.0, 0.0);
                                                cx.notify();
                                            })),
                                    )
                                },
                            )
                            .when(narrow, |row| {
                                row.child(
                                    Button::new("staff-narrow-drawer-close")
                                        .custom(self.staff_button_style(false, cx))
                                        .xsmall()
                                        .w(px(26.))
                                        .h(px(26.))
                                        .p(px(0.))
                                        .rounded(px(7.))
                                        .icon(IconName::Close)
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.staff.matters.preview = None;
                                            app.staff.ws.narrow_drawer_open = false;
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                },
            );

        let body: Stateful<Div> = if let Some(preview) = delivery_preview {
            preview
        } else {
            match tab {
                StaffRightTab::KnowledgeMap if has_map && !self.staff.matters.graph => {
                    self.render_matter(false, window, cx)
                }
                StaffRightTab::Files => self.render_matter(true, window, cx),
                StaffRightTab::KnowledgeMap => self.render_knowledge_map_tab(width, window, cx),
                StaffRightTab::Decisions => self.render_decisions_tab(false, cx),
                StaffRightTab::Radar if empty => div()
                    .id("staff-overview-empty")
                    .p(px(16.))
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.matter.none")),
                StaffRightTab::Radar => self.render_radar_tab(window, cx),
            }
        };

        div()
            .id("staff-right-pane")
            .debug_selector(|| "staff-right-pane".into())
            .w(px(width))
            .flex_none()
            .h_full()
            .bg(rgba(if self.theme_id == ui::ThemeId::InkBlack {
                0x101010ff
            } else {
                theme.graphite
            }))
            .when(!narrow, |pane| {
                pane.border_l_1().border_color(rgba(0xffffff1c))
            })
            .when(narrow, |pane| pane.rounded(px(19.)))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
    }

    pub(super) fn render_narrow_staff_right_drawer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let viewport_w = f32::from(window.viewport_size().width);
        let drawer_w = (viewport_w - 24.0).clamp(320.0, 432.0);
        div()
            .id("staff-narrow-drawer-backdrop")
            .debug_selector(|| "staff-narrow-drawer-backdrop".into())
            .absolute()
            .inset_0()
            .bg(rgba(0x000000c2))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    app.staff.matters.preview = None;
                    app.staff.matters.file_preview = None;
                    app.staff.ws.narrow_drawer_open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .absolute()
                    .top(px(8.))
                    .bottom(px(12.))
                    .right(px(12.))
                    .rounded(px(20.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgba(self.staff_line_strong()))
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.render_staff_right_pane(drawer_w, window, cx)),
            )
    }

    fn right_tab_btn(
        &self,
        kind: StaffRightTab,
        id: &'static str,
        label: &'static str,
        badge: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let selected = self.staff.ws.right_tab == kind;
        let bg = if selected { 0x1c1c1cff } else { 0x00000000 };
        let hover_bg = if selected {
            self.staff_raised()
        } else {
            with_alpha(theme.text_primary, 16)
        };
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .h(px(26.))
            .px(px(7.))
            .rounded(px(7.))
            .bg(rgba(bg))
            .hover(move |s| s.bg(rgba(hover_bg)))
            .active(move |s| s.bg(rgba(with_alpha(theme.accent, 52))))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(13.))
            .when(selected, |d| d.font_medium())
            .text_color(rgba(if selected {
                theme.text_primary
            } else {
                theme.text_secondary
            }))
            .child(
                gpui::svg()
                    .size(px(14.))
                    .path(match kind {
                        StaffRightTab::Files => "icons/folder.svg",
                        StaffRightTab::Decisions => "icons/refresh.svg",
                        _ => "icons/grid.svg",
                    })
                    .text_color(rgba(theme.text_secondary)),
            )
            .child(label)
            .when(badge > 0, |row| {
                row.child(
                    div()
                        .px(px(5.))
                        .py(px(0.5))
                        .rounded_full()
                        .bg(rgba(with_alpha(theme.accent_warm, 42)))
                        .text_size(px(10.))
                        .font_semibold()
                        .text_color(rgba(theme.accent_warm))
                        .child(badge.to_string()),
                )
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                app.staff.matters.graph = false;
                app.staff.matters.preview = None;
                app.staff.matters.file_preview = None;
                app.staff.ws.right_tab = kind;
                cx.notify();
            }))
    }
}
