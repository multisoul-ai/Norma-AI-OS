//! 幕僚右栏容器（知识地图 / 决策记录 / 全局雷达三标签，宽窗分栏与 `<1180px` 窄窗浮层抽屉）。

use super::workspace_state::StaffRightTab;
use super::*;
use gpui::{div, prelude::*, px, rgba, Div, MouseButton, Stateful, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    IconName, Sizable,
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

        let tabs = div()
            .flex_none()
            .h(px(40.))
            .px(px(10.))
            .border_b_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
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
                    )),
            )
            .when(narrow, |bar| {
                bar.child(
                    Button::new("staff-narrow-drawer-close")
                        .custom(self.staff_button_style(false, cx))
                        .xsmall()
                        .w(px(26.))
                        .h(px(26.))
                        .rounded(px(6.))
                        .icon(IconName::Close)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.staff.ws.narrow_drawer_open = false;
                            cx.notify();
                        })),
                )
            });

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
            .rounded(px(16.))
            .bg(rgba(theme.panel))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(tabs)
            .child(body)
    }

    pub(super) fn render_narrow_staff_right_drawer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let viewport_w = f32::from(window.viewport_size().width);
        let drawer_w = (viewport_w - 24.0).clamp(320.0, 424.0);
        div()
            .id("staff-narrow-drawer-backdrop")
            .debug_selector(|| "staff-narrow-drawer-backdrop".into())
            .absolute()
            .inset_0()
            .bg(rgba(0x00000078))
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
                    .top(px(48.))
                    .bottom(px(12.))
                    .right(px(8.))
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
    ) -> Button {
        let theme = self.staff_theme();
        let selected = self.staff.ws.right_tab == kind;
        let mut inner = div()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(12.))
            .child(label);
        if badge > 0 {
            inner = inner.child(
                div()
                    .px(px(5.))
                    .rounded_full()
                    .bg(rgba(with_alpha(theme.accent_warm, 42)))
                    .text_size(px(10.))
                    .text_color(rgba(theme.accent_warm))
                    .child(badge.to_string()),
            );
        }
        Button::new(id)
            .debug_selector(move || id.to_owned())
            .custom(self.staff_button_style(selected, cx))
            .xsmall()
            .h(px(28.))
            .px(px(9.))
            .rounded_full()
            .child(inner)
            .on_click(cx.listener(move |app, _, _, cx| {
                app.staff.ws.right_tab = kind;
                cx.notify();
            }))
    }
}
