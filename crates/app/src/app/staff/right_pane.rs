//! 幕僚右栏容器（凹槽分段控制条：知识地图 / 决策记录 / 全局雷达 + 展开全图按钮 + 窄窗浮层抽屉）。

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
        let tab = self.staff.ws.right_tab;
        let pending = self.staff.ws.pending_decision_count();
        let narrow = f32::from(window.viewport_size().width) < 1180.0;
        let has_map = self.staff.ws.focused_map().is_some();

        let seg = div()
            .p(px(3.))
            .rounded(px(10.))
            .bg(rgba(self.staff_field()))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .items_center()
            .gap(px(2.))
            .child(self.right_tab_btn(
                StaffRightTab::KnowledgeMap,
                "staff-tab-map",
                t("staff.right.tab_map"),
                0,
                cx,
            ))
            .child(self.right_tab_btn(
                StaffRightTab::Decisions,
                "staff-tab-decisions",
                t("staff.right.tab_decisions"),
                pending,
                cx,
            ))
            .child(self.right_tab_btn(
                StaffRightTab::Radar,
                "staff-tab-radar",
                t("staff.right.tab_radar"),
                0,
                cx,
            ));

        let header = div()
            .flex_none()
            .h(px(44.))
            .px(px(12.))
            .rounded_t(px(19.))
            .bg(rgba(theme.panel))
            .border_b_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(seg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .when(tab == StaffRightTab::KnowledgeMap && has_map, |row| {
                        row.child(
                            Button::new("staff-map-expand-btn")
                                .debug_selector(|| "staff-map-expand-btn".into())
                                .custom(self.staff_neutral_style(cx))
                                .xsmall()
                                .h(px(26.))
                                .px(px(8.))
                                .rounded(px(7.))
                                .icon(IconName::Maximize)
                                .label(t("staff.map.expand_button"))
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.staff.ws.map_expanded = true;
                                    app.staff.ws.map_pan = (0.0, 0.0);
                                    cx.notify();
                                })),
                        )
                    })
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
                                    app.staff.ws.narrow_drawer_open = false;
                                    cx.notify();
                                })),
                        )
                    }),
            );

        let body: Stateful<Div> = match tab {
            StaffRightTab::KnowledgeMap => self.render_knowledge_map_tab(window, cx),
            StaffRightTab::Decisions => self.render_decisions_tab(window, cx),
            StaffRightTab::Radar => self.render_radar_tab(window, cx),
        };

        div()
            .id("staff-right-pane")
            .debug_selector(|| "staff-right-pane".into())
            .w(px(width))
            .flex_none()
            .h_full()
            .rounded(px(20.))
            .bg(rgba(if narrow {
                self.staff_panel_subtle()
            } else {
                appearance::workspace_panel(self.staff_panel_subtle())
            }))
            .border_1()
            .border_color(rgba(self.staff_line()))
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
        let bg = if selected {
            self.staff_raised()
        } else {
            0x00000000
        };
        let hover_bg = if selected {
            self.staff_raised()
        } else {
            with_alpha(theme.text_primary, 16)
        };
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .h(px(26.))
            .px(px(10.))
            .rounded(px(7.))
            .bg(rgba(bg))
            .hover(move |s| s.bg(rgba(hover_bg)))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(12.))
            .when(selected, |d| d.font_medium())
            .text_color(rgba(if selected {
                theme.text_primary
            } else {
                theme.text_secondary
            }))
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
                app.staff.ws.right_tab = kind;
                cx.notify();
            }))
    }
}
