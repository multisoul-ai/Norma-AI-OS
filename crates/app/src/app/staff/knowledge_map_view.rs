//! 右栏「知识地图」标签页：进度头部、自上而下收敛流程图与最近决策预览。

use super::workspace_state::StaffRightTab;
use super::*;
use brain::knowledge_map::compute_metrics;
use gpui::{div, prelude::*, px, rgba, Div, Stateful, Window};
use norma::protocol::MessageIntent;
use ui::component::{
    button::{Button, ButtonVariants},
    IconName, Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_knowledge_map_tab(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let focused_wish = self.staff.ws.focused_wish().cloned();
        let focused_map = self.staff.ws.focused_map().cloned();

        let Some(map) = focused_map else {
            return self.render_knowledge_map_empty(focused_wish, cx);
        };
        let metrics = compute_metrics(&map);
        let selected_node = self.staff.ws.selected_node(&map).cloned();
        let selected_id = selected_node.as_ref().map(|n| n.id.as_str());
        let rem = metrics.remaining_count;
        let gist_open = self.staff.ws.decisions_gist_open;

        let header = div()
            .flex_none()
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.5))
                            .font_semibold()
                            .child(if !map.destination_summary.trim().is_empty() {
                                map.destination_summary.clone()
                            } else {
                                focused_wish
                                    .as_ref()
                                    .map(|w| w.title.clone())
                                    .unwrap_or_else(|| map.id.clone())
                            }),
                    )
                    .child(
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
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        div()
                            .px(px(7.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(rgba(with_alpha(
                                if rem == 0 {
                                    theme.success
                                } else {
                                    theme.accent_cyan
                                },
                                30,
                            )))
                            .text_size(px(11.))
                            .text_color(rgba(if rem == 0 {
                                theme.success
                            } else {
                                theme.accent_cyan
                            }))
                            .child(if rem == 0 {
                                t("staff.map.reached_dest").to_owned()
                            } else {
                                tf("staff.map.remaining_to_dest", &[("count", rem.to_string())])
                            }),
                    )
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(rgba(with_alpha(theme.text_primary, 16)))
                            .text_size(px(10.5))
                            .text_color(rgba(theme.text_secondary))
                            .child(tf(
                                "staff.map.rev_badge",
                                &[("rev", map.revision.to_string())],
                            )),
                    )
                    .when(!map.decisions_so_far.is_empty(), |row| {
                        row.child(
                            Button::new("staff-map-decisions-gist")
                                .custom(self.staff_button_style(gist_open, cx))
                                .xsmall()
                                .h(px(22.))
                                .px(px(7.))
                                .rounded_full()
                                .label(tf(
                                    "staff.map.decisions_so_far",
                                    &[("count", map.decisions_so_far.len().to_string())],
                                ))
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.staff.ws.decisions_gist_open =
                                        !app.staff.ws.decisions_gist_open;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(gist_open && !map.decisions_so_far.is_empty(), |col| {
                let mut gist = div()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(rgba(theme.panel_high))
                    .flex()
                    .flex_col()
                    .gap(px(3.));
                for item in &map.decisions_so_far {
                    gist = gist.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgba(theme.text_secondary))
                            .child(format!("· {} — {}", item.title, item.summary)),
                    );
                }
                col.child(gist)
            });

        let graph_area = div()
            .id("staff-map-scroll")
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .px(px(8.))
            .py(px(8.))
            .flex()
            .justify_center()
            .child(self.render_knowledge_map_graph(&map, false, 1.0, selected_id, cx));

        let detail = selected_node
            .as_ref()
            .map(|node| self.render_map_node_detail(&map, node, cx));

        div()
            .id("staff-map-tab")
            .debug_selector(|| "staff-map-tab".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .child(graph_area)
            .children(detail)
            .child(self.render_recent_decisions_footer(cx))
    }

    fn render_knowledge_map_empty(
        &self,
        wish: Option<norma::protocol::Wish>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let chart_btn = wish.map(|w| {
            let wish_id = w.id.clone();
            let title = w.title.clone();
            let area_id = w.area_id.clone();
            Button::new("staff-map-chart-btn")
                .debug_selector(|| "staff-map-chart-btn".into())
                .custom(self.staff_primary_style(cx))
                .small()
                .h(px(32.))
                .px(px(14.))
                .rounded_full()
                .label(t("staff.map.chart_button"))
                .on_click(cx.listener(move |app, _, _, cx| {
                    let prompt = tf("staff.map.chart_prompt", &[("title", title.clone())]);
                    app.send_workspace_staff_message(
                        prompt,
                        Some(MessageIntent::ChartMap {
                            wish_id: wish_id.clone(),
                        }),
                        area_id.clone(),
                        cx,
                    );
                }))
        });

        div()
            .id("staff-map-tab")
            .debug_selector(|| "staff-map-tab".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .px(px(20.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_semibold()
                            .child(t("staff.map.empty_title")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_center()
                            .text_color(rgba(theme.text_secondary))
                            .child(t("staff.map.empty_hint")),
                    )
                    .children(chart_btn),
            )
            .child(self.render_recent_decisions_footer(cx))
    }

    fn render_recent_decisions_footer(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.staff_theme();
        let recent: Vec<_> = self.staff.ws.decisions.iter().take(2).cloned().collect();
        let mut foot = div()
            .flex_none()
            .border_t_1()
            .border_color(rgba(self.staff_line()))
            .px(px(12.))
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_semibold()
                            .text_color(rgba(theme.text_secondary))
                            .child(t("staff.map.recent_decisions")),
                    )
                    .child(
                        Button::new("staff-map-all-decisions")
                            .custom(self.staff_link_style(cx))
                            .xsmall()
                            .h(px(22.))
                            .px(px(6.))
                            .label(t("staff.map.view_all_decisions"))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.ws.right_tab = StaffRightTab::Decisions;
                                cx.notify();
                            })),
                    ),
            );
        for rec in recent {
            foot = foot.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .text_size(px(11.))
                    .text_color(rgba(theme.text_secondary))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .child(super::decisions_panel::localized_decision_title(&rec.title)),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgba(theme.text_tertiary))
                            .child(rec.project_name),
                    ),
            );
        }
        foot
    }
}
