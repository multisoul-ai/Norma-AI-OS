//! 右栏「知识地图」标签页：5 行 Wayfinder Hero（20px KPI + 6 段堆叠进度条 + 直达路径开关）、点阵 DAG、折叠已排除与最近决策卡片。

use super::knowledge_map_sections::legend_item;
use super::*;
use brain::knowledge_map::compute_metrics;
use gpui::{div, prelude::*, px, rgba, Div, Stateful, Window};
use norma::protocol::{MapNodeCategory, NodeStatus};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_knowledge_map_tab(
        &mut self,
        window: &mut Window,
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
        let rem = metrics.known_remaining();
        let fog = metrics.fog_count;
        let gist_open = self.staff.ws.decisions_gist_open;
        let crit_only = self.staff.ws.critical_path_only;
        // 6 段堆叠进度条严格互斥计数（不含 Destination 与 Excluded），同时统计 AI 与人工决策分布。
        let (mut seg_done, mut seg_run, mut seg_hitl, mut seg_ready, mut seg_fog, mut seg_blocked) =
            (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
        let (mut ai_total, mut human_total) = (0usize, 0usize);
        for n in &map.nodes {
            if n.status == NodeStatus::Excluded {
                continue;
            }
            if n.category == MapNodeCategory::Destination {
                human_total += 1;
                continue;
            }
            if n.actor == norma::protocol::NodeActor::Ai {
                ai_total += 1;
            } else {
                human_total += 1;
            }
            if n.status == NodeStatus::Done {
                seg_done += 1;
            } else if n.category == MapNodeCategory::Fog {
                seg_fog += 1;
            } else {
                match n.status {
                    NodeStatus::Running => seg_run += 1,
                    NodeStatus::WaitingHitl | NodeStatus::Failed => seg_hitl += 1,
                    NodeStatus::Ready => seg_ready += 1,
                    NodeStatus::Pending => seg_blocked += 1,
                    NodeStatus::Done | NodeStatus::Excluded => {}
                }
            }
        }
        let excluded_nodes: Vec<_> = map
            .nodes
            .iter()
            .filter(|n| n.status == NodeStatus::Excluded)
            .cloned()
            .collect();

        // 5 行 Wayfinder Hero
        let hero = div()
            .flex_none()
            .px(px(14.))
            .pt(px(12.))
            .pb(px(10.))
            .bg(rgba(theme.panel))
            .border_b_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .flex_col()
            .gap(px(8.))
            // Row 1: Kicker + rev N + 已决结论切换胶囊
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().size(px(6.)).rounded_full().bg(rgba(theme.accent)))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_semibold()
                                    .text_color(rgba(theme.text_secondary))
                                    .child(t("staff.map.kicker")),
                            )
                            .child(
                                div()
                                    .px(px(6.))
                                    .py(px(1.))
                                    .rounded(px(5.))
                                    .bg(rgba(self.staff_field()))
                                    .border_1()
                                    .border_color(rgba(self.staff_line()))
                                    .text_size(px(10.))
                                    .text_color(rgba(theme.text_secondary))
                                    .child(tf(
                                        "staff.map.rev_badge",
                                        &[("rev", map.revision.to_string())],
                                    )),
                            )
                            .child(
                                div()
                                    .px(px(6.))
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(rgba(with_alpha(
                                        if map.execution_approved {
                                            theme.success
                                        } else {
                                            theme.accent_warm
                                        },
                                        26,
                                    )))
                                    .text_size(px(10.))
                                    .font_semibold()
                                    .text_color(rgba(if map.execution_approved {
                                        theme.success
                                    } else {
                                        theme.accent_warm
                                    }))
                                    .child(if map.execution_approved {
                                        t("staff.map.mode_auto_driving")
                                    } else {
                                        t("staff.map.mode_awaiting_approval")
                                    }),
                            ),
                    )
                    .when(!map.decisions_so_far.is_empty(), |row| {
                        row.child(
                            Button::new("staff-map-decisions-gist")
                                .custom(self.staff_button_style(gist_open, cx))
                                .xsmall()
                                .h(px(21.))
                                .px(px(7.))
                                .rounded_full()
                                .bg(rgba(with_alpha(theme.success, 28)))
                                .text_color(rgba(theme.success))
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
            // Row 2: 15px 终点标题
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(15.))
                    .font_semibold()
                    .text_color(rgba(theme.text_primary))
                    .child(if !map.destination_summary.trim().is_empty() {
                        map.destination_summary.clone()
                    } else {
                        focused_wish
                            .as_ref()
                            .map(|w| w.title.clone())
                            .unwrap_or_else(|| map.id.clone())
                    }),
            )
            // Row 3: 20px 粗体 KPI + 迷雾虚线胶囊 + 关键路径/前沿（flex_wrap 防英文长文案溢出裁切）
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(7.))
                            .child(
                                div()
                                    .text_size(px(19.))
                                    .font_bold()
                                    .text_color(rgba(if metrics.reached {
                                        theme.success
                                    } else {
                                        theme.text_primary
                                    }))
                                    .child(if metrics.reached {
                                        t("staff.map.reached_dest").to_owned()
                                    } else {
                                        tf(
                                            "staff.map.remaining_to_dest",
                                            &[("count", rem.to_string())],
                                        )
                                    }),
                            )
                            .child(if fog > 0 {
                                div()
                                    .px(px(7.))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(rgba(with_alpha(theme.accent_violet, 30)))
                                    .border_1()
                                    .border_dashed()
                                    .border_color(rgba(with_alpha(theme.accent_violet, 130)))
                                    .text_size(px(10.5))
                                    .font_semibold()
                                    .text_color(rgba(theme.accent_violet))
                                    .child(tf("staff.map.fog_count", &[("count", fog.to_string())]))
                            } else {
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgba(theme.text_tertiary))
                                    .child(t("staff.map.no_fog"))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded_full()
                                    .bg(rgba(self.staff_field()))
                                    .text_size(px(10.))
                                    .font_semibold()
                                    .text_color(rgba(theme.text_secondary))
                                    .child(if metrics.critical_hops == 1 {
                                        t("staff.map.critical_hops_one").to_owned()
                                    } else {
                                        tf(
                                            "staff.map.critical_hops",
                                            &[("count", metrics.critical_hops.to_string())],
                                        )
                                    }),
                            )
                            .when(!metrics.frontier.is_empty(), |row| {
                                row.child(
                                    div()
                                        .px(px(7.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(rgba(self.staff_selected_bg()))
                                        .text_size(px(10.))
                                        .font_semibold()
                                        .text_color(rgba(theme.accent))
                                        .child(tf(
                                            "staff.map.frontier_count",
                                            &[("count", metrics.frontier.len().to_string())],
                                        )),
                                )
                            })
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded_full()
                                    .bg(rgba(self.staff_field()))
                                    .text_size(px(10.))
                                    .font_medium()
                                    .text_color(rgba(theme.text_secondary))
                                    .child(tf(
                                        "staff.map.actor_split",
                                        &[
                                            ("ai", ai_total.to_string()),
                                            ("human", human_total.to_string()),
                                        ],
                                    )),
                            ),
                    ),
            )
            // Row 4: 6 段互斥堆叠进度条
            .child(self.render_stacked_progress_bar(&[
                (seg_done, theme.success),
                (seg_run, theme.accent_cyan),
                (seg_hitl, theme.accent_warm),
                (seg_ready, theme.accent),
                (seg_blocked, with_alpha(theme.text_tertiary, 108)),
                (seg_fog, theme.accent_violet),
            ]))
            // Row 5: 图例 + 「直达路径」关键路径高亮开关
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(legend_item(
                                theme.success,
                                t("staff.map.legend_done"),
                                theme.text_tertiary,
                            ))
                            .child(legend_item(
                                theme.accent_cyan,
                                t("staff.map.legend_running"),
                                theme.text_tertiary,
                            ))
                            .child(legend_item(
                                theme.accent,
                                t("staff.map.legend_frontier"),
                                theme.text_tertiary,
                            ))
                            .child(legend_item(
                                theme.accent_violet,
                                t("staff.map.legend_fog"),
                                theme.text_tertiary,
                            )),
                    )
                    .child(
                        Button::new("staff-map-critical-toggle")
                            .debug_selector(|| "staff-map-critical-toggle".into())
                            .custom(self.staff_button_style(crit_only, cx))
                            .xsmall()
                            .h(px(22.))
                            .px(px(8.))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(if crit_only {
                                self.staff_selected_line()
                            } else {
                                self.staff_line()
                            }))
                            .label(t("staff.map.critical_toggle"))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.ws.critical_path_only = !app.staff.ws.critical_path_only;
                                cx.notify();
                            })),
                    ),
            )
            .when(gist_open && !map.decisions_so_far.is_empty(), |col| {
                let mut gist = div()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(9.))
                    .bg(rgba(self.staff_panel_subtle()))
                    .border_1()
                    .border_color(rgba(self.staff_line()))
                    .flex()
                    .flex_col()
                    .gap(px(4.));
                for item in &map.decisions_so_far {
                    gist = gist.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgba(theme.text_secondary))
                            .child(format!("✓ {} — {}", item.title, item.summary)),
                    );
                }
                col.child(gist)
            });

        let mut scroll_col = div()
            .id("staff-map-scroll")
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .px(px(10.))
            .py(px(10.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .child(self.render_knowledge_map_graph(&map, false, 1.0, selected_id, cx));

        if !excluded_nodes.is_empty() {
            let open = self.staff.ws.excluded_nodes_open;
            let mut oos = div()
                .flex_none()
                .w_full()
                .rounded(px(10.))
                .bg(rgba(theme.panel))
                .border_1()
                .border_color(rgba(self.staff_line()))
                .px(px(10.))
                .py(px(7.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    Button::new("staff-map-oos-toggle")
                        .custom(self.staff_button_style(false, cx))
                        .xsmall()
                        .h(px(22.))
                        .justify_start()
                        .label(format!(
                            "{} {}",
                            if open { "▾" } else { "▸" },
                            tf(
                                "staff.map.out_of_scope",
                                &[("count", excluded_nodes.len().to_string())],
                            )
                        ))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.staff.ws.excluded_nodes_open = !app.staff.ws.excluded_nodes_open;
                            cx.notify();
                        })),
                );
            if open {
                for n in excluded_nodes {
                    let nid = n.id.clone();
                    oos = oos.child(
                        div()
                            .id(gpui::SharedString::from(format!("oos-node-{}", n.id)))
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgba(with_alpha(theme.text_primary, 14))))
                            .text_size(px(11.5))
                            .text_color(rgba(theme.text_tertiary))
                            .line_through()
                            .child(n.title)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.staff.ws.selected_node_id = Some(nid.clone());
                                cx.notify();
                            })),
                    );
                }
            }
            scroll_col = scroll_col.child(oos);
        }

        scroll_col = scroll_col.child(self.render_recent_decisions_box(cx));
        let detail = selected_node
            .as_ref()
            .map(|node| self.render_map_node_detail(&map, node, cx));

        let worker_bar = self.render_map_worker_bar(&map, window, cx);
        div()
            .id("staff-map-tab")
            .debug_selector(|| "staff-map-tab".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(hero)
            .child(worker_bar)
            .child(scroll_col)
            .children(detail)
    }
}
