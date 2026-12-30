//! 知识地图可关闭节点详情抽屉：类别/角色徽章、目标框、可点击前置/解锁依赖芯片、产物链接与分状态操作。

use super::appearance::{blend_rgb, category_badge_colors};
use super::knowledge_map_canvas::{actor_label, category_label, node_status_label};
use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Stateful};
use norma::protocol::{KnowledgeMap, MapNode, MapNodeCategory, NodeStatus, NodeWorkerState};
use ui::component::{
    button::{Button, ButtonVariants},
    IconName, Sizable, StyledExt,
};
use ui::i18n::text as t;
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_map_node_detail(
        &self,
        map: &KnowledgeMap,
        node: &MapNode,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let (cat_bg, cat_fg) = category_badge_colors(theme, node.category);
        let failed_review =
            node.status == NodeStatus::Done && map.delivery.defects.contains(&node.id);
        let status = if failed_review {
            t("staff.matter.failed_review")
        } else {
            node_status_label(node, map.host_schedule.is_some())
        };
        let pending_review = node.status == NodeStatus::Running
            && node.worker_state == Some(NodeWorkerState::FinishedPendingReview);

        let blockers: Vec<&MapNode> = node
            .blocked_by
            .iter()
            .filter_map(|id| map.nodes.iter().find(|n| &n.id == id))
            .collect();
        let unlocks: Vec<&MapNode> = map
            .nodes
            .iter()
            .filter(|other| other.blocked_by.iter().any(|d| d == &node.id))
            .collect();

        let mut panel = div()
            .id("staff-map-detail")
            .debug_selector(|| "staff-map-detail".into())
            .flex_none()
            .border_t_1()
            .border_color(rgba(self.staff_line_strong()))
            .bg(rgba(theme.panel))
            .px(px(14.))
            .py(px(11.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(5.))
                                    .child(
                                        div()
                                            .px(px(6.))
                                            .py(px(1.5))
                                            .rounded(px(5.))
                                            .bg(rgba(cat_bg))
                                            .text_size(px(10.))
                                            .font_medium()
                                            .text_color(rgba(cat_fg))
                                            .child(category_label(node.category)),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.))
                                            .py(px(1.5))
                                            .rounded(px(5.))
                                            .bg(rgba(self.staff_field()))
                                            .text_size(px(10.))
                                            .text_color(rgba(theme.text_secondary))
                                            .child(format!(
                                                "{} · {}",
                                                actor_label(node.actor),
                                                status
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_semibold()
                                    .text_color(rgba(theme.text_primary))
                                    .child(node.title.clone()),
                            ),
                    )
                    .child(
                        Button::new("staff-map-detail-close")
                            .custom(self.staff_button_style(false, cx))
                            .xsmall()
                            .w(px(24.))
                            .h(px(24.))
                            .p(px(0.))
                            .rounded(px(6.))
                            .icon(IconName::Close)
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.ws.selected_node_id = None;
                                cx.notify();
                            })),
                    ),
            );

        if failed_review {
            let reason = map
                .delivery
                .defect_reasons
                .get(&node.id)
                .or(map.delivery.blocked.as_ref())
                .or_else(|| {
                    map.delivery
                        .rejected
                        .as_ref()
                        .map(|snapshot| &snapshot.report)
                });
            if let Some(reason) = reason {
                let label =
                    if map.delivery.defects.len() > 1 && map.delivery.defect_reasons.is_empty() {
                        t("staff.matter.shared")
                    } else {
                        t("staff.matter.reason")
                    };
                panel = panel.child(
                    div()
                        .text_size(px(11.))
                        .whitespace_normal()
                        .text_color(rgba(theme.accent_warm))
                        .child(format!("{label}{reason}")),
                );
            }
        } else if node.status != NodeStatus::Done
            && map.delivery.blocked.is_none()
            && map.delivery.target.is_none()
        {
            let policy_key = if node.category == MapNodeCategory::Destination {
                "staff.map.policy_destination"
            } else if node.actor == norma::protocol::NodeActor::Ai {
                "staff.map.policy_ai_auto"
            } else {
                "staff.map.policy_human_gate"
            };
            panel = panel.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(
                        if node.actor == norma::protocol::NodeActor::Ai
                            && node.category != MapNodeCategory::Destination
                        {
                            theme.accent
                        } else {
                            theme.accent_warm
                        },
                    ))
                    .child(t(policy_key)),
            );
        }
        if !node.question_or_goal.trim().is_empty() {
            panel = panel.child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(9.))
                    .bg(rgba(self.staff_panel_subtle()))
                    .border_1()
                    .border_color(rgba(self.staff_line()))
                    .text_size(px(11.5))
                    .text_color(rgba(theme.text_secondary))
                    .child(node.question_or_goal.clone()),
            );
        }
        if !blockers.is_empty() || !unlocks.is_empty() {
            panel = panel.child(self.render_dependency_chips(map, &blockers, &unlocks, cx));
        }
        if pending_review {
            panel = panel.child(
                div()
                    .px(px(9.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(rgba(with_alpha(theme.accent_violet, 26)))
                    .border_1()
                    .border_color(rgba(with_alpha(theme.accent_violet, 95)))
                    .text_size(px(11.))
                    .text_color(rgba(theme.accent_violet))
                    .child(if map.host_schedule.is_some() {
                        t("staff.map_worker.pending_check")
                    } else {
                        t("staff.map.pending_review_hint")
                    }),
            );
        }
        if node.status == NodeStatus::WaitingHitl || node.pending_question_id.is_some() {
            panel = panel.child(
                div()
                    .px(px(9.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(rgba(with_alpha(theme.accent_warm, 26)))
                    .border_1()
                    .border_color(rgba(with_alpha(theme.accent_warm, 100)))
                    .text_size(px(11.))
                    .text_color(rgba(theme.accent_warm))
                    .child(t("staff.map.waiting_hitl_hint")),
            );
        }
        if let Some(reason) = node.failure_reason.as_deref().filter(|_| !failed_review) {
            panel = panel.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.destructive))
                    .child(
                        known_error_message(reason)
                            .map(|msg| msg.as_str().to_owned())
                            .unwrap_or_else(|| reason.to_owned()),
                    ),
            );
        }
        if let Some(res) = node.resolution_summary.as_deref() {
            let worker_result = map.host_schedule.is_some()
                && node.updated_by == norma::protocol::DecisionActor::Runtime
                && node.actor == norma::protocol::NodeActor::Ai
                && node.category != MapNodeCategory::Destination;
            let (label, tone) = if failed_review || worker_result {
                (t("staff.matter.worker_summary"), theme.text_secondary)
            } else {
                (t("staff.map.resolution"), theme.success)
            };
            panel = panel.child(
                div()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .bg(rgba(blend_rgb(theme.panel, tone, 0.12)))
                    .border_1()
                    .border_color(rgba(with_alpha(tone, 96)))
                    .text_size(px(11.5))
                    .text_color(rgba(tone))
                    .child(format!("{label} · {res}")),
            );
        }
        if !node.artifact_refs.is_empty() {
            let mut links = div().flex().items_center().flex_wrap().gap(px(4.)).child(
                div()
                    .text_size(px(10.))
                    .text_color(rgba(theme.text_tertiary))
                    .child(t("staff.map.artifacts_label")),
            );
            for (idx, path) in node.artifact_refs.iter().take(3).enumerate() {
                let target = path.clone();
                let label = std::path::Path::new(path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.clone());
                links = links.child(
                    Button::new(gpui::SharedString::from(format!(
                        "staff-node-artifact-{}-{idx}",
                        node.id
                    )))
                    .custom(self.staff_neutral_style(cx))
                    .xsmall()
                    .h(px(21.))
                    .px(px(7.))
                    .rounded(px(5.))
                    .label(label)
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_staff_link(&target, window, cx);
                    })),
                );
            }
            panel = panel.child(links);
        }
        panel.child(self.render_map_node_actions(map, node, cx))
    }

    pub(super) fn render_dependency_chips(
        &self,
        map: &KnowledgeMap,
        blockers: &[&MapNode],
        unlocks: &[&MapNode],
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.staff_theme();
        let mut wrap = div().flex().flex_col().gap(px(5.));
        if !blockers.is_empty() {
            let mut row = div().flex().items_center().flex_wrap().gap(px(4.)).child(
                div()
                    .text_size(px(10.))
                    .text_color(rgba(theme.text_tertiary))
                    .child(t("staff.map.deps_blocked_by")),
            );
            for dep in blockers {
                let nid = dep.id.clone();
                let failed = map.delivery.defects.contains(&dep.id);
                let done = dep.status == NodeStatus::Done && !failed;
                row = row.child(
                    div()
                        .id(gpui::SharedString::from(format!("dep-in-{}", dep.id)))
                        .px(px(7.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .bg(rgba(if done {
                            with_alpha(theme.success, 28)
                        } else {
                            self.staff_field()
                        }))
                        .cursor_pointer()
                        .text_size(px(10.5))
                        .text_color(rgba(if done {
                            theme.success
                        } else {
                            theme.text_secondary
                        }))
                        .child(if done {
                            format!("✓ {}", dep.title)
                        } else if failed {
                            format!("{} · {}", dep.title, t("staff.matter.failed_review"))
                        } else {
                            dep.title.clone()
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.staff.ws.selected_node_id = Some(nid.clone());
                            cx.notify();
                        })),
                );
            }
            wrap = wrap.child(row);
        }
        if !unlocks.is_empty() {
            let mut row = div().flex().items_center().flex_wrap().gap(px(4.)).child(
                div()
                    .text_size(px(10.))
                    .text_color(rgba(theme.text_tertiary))
                    .child(t("staff.map.deps_unlocks")),
            );
            for next in unlocks {
                let nid = next.id.clone();
                let is_dest = next.category == MapNodeCategory::Destination;
                row = row.child(
                    div()
                        .id(gpui::SharedString::from(format!("dep-out-{}", next.id)))
                        .px(px(7.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .bg(rgba(if is_dest {
                            self.staff_selected_bg()
                        } else {
                            self.staff_field()
                        }))
                        .cursor_pointer()
                        .text_size(px(10.5))
                        .text_color(rgba(if is_dest {
                            theme.accent
                        } else {
                            theme.text_secondary
                        }))
                        .child(if is_dest {
                            format!("★ {}", next.title)
                        } else {
                            next.title.clone()
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.staff.ws.selected_node_id = Some(nid.clone());
                            cx.notify();
                        })),
                );
            }
            wrap = wrap.child(row);
        }
        wrap
    }
}
