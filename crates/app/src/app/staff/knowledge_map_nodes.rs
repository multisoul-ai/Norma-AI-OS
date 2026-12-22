//! 知识地图高保真节点卡片、终点锚卡（Destination）与状态/类别文案映射。

use super::appearance::{category_badge_colors, map_node_palette};
use super::knowledge_map_layout::{LocalRect, FIT_MIN_SCALE};
use super::knowledge_map_paint::paint_fog_stripes;
use super::*;
use gpui::{
    canvas, div, linear_color_stop, linear_gradient, prelude::*, px, rgba, Div, MouseButton,
    Stateful,
};
use norma::protocol::{MapNode, MapNodeCategory, NodeActor, NodeStatus, NodeWorkerState};
use runtime::island::bloub::Mood;
use ui::component::StyledExt;
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

pub(super) struct NodeCardStyle {
    pub rect: LocalRect,
    pub hosted: bool,
    pub dist: Option<usize>,
    pub selected: bool,
    pub highlighted: bool,
    pub critical: bool,
    pub dimmed: bool,
    pub horizontal: bool,
    pub scale: f32,
    pub remaining: usize,
    pub fog_count: usize,
}

impl MultisoulApp {
    pub(super) fn render_destination_node_card(
        &self,
        node: &MapNode,
        style: NodeCardStyle,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let reached =
            node.status == NodeStatus::Done || (style.remaining == 0 && style.fog_count == 0);
        let node_id = node.id.clone();
        let prefix = if style.horizontal { "h" } else { "v" };
        let elem_id = format!("staff-map-node-{prefix}-{}", node.id);
        let sel_id = format!("staff-map-node-{}", node.id);
        let fs = style.scale.clamp(FIT_MIN_SCALE, 1.0);
        let grad_a = if reached {
            super::appearance::blend_rgb(theme.panel, theme.success, 0.22)
        } else {
            super::appearance::blend_rgb(theme.panel, theme.accent_violet, 0.20)
        };
        let grad_b = if reached {
            super::appearance::blend_rgb(theme.panel, theme.success, 0.12)
        } else {
            super::appearance::blend_rgb(theme.panel, theme.accent_cyan, 0.18)
        };
        let border = if style.selected {
            theme.accent
        } else if reached {
            with_alpha(theme.success, 175)
        } else {
            with_alpha(theme.accent, 150)
        };
        let badge_text = if reached {
            t("staff.map.reached_dest").to_owned()
        } else if style.fog_count > 0 {
            format!("{} + {}", style.remaining, style.fog_count)
        } else {
            tf(
                "staff.wishes.remaining",
                &[("count", style.remaining.to_string())],
            )
        };

        div()
            .id(gpui::SharedString::from(elem_id))
            .debug_selector(move || sel_id.clone())
            .absolute()
            .left(px(style.rect.x))
            .top(px(style.rect.y))
            .w(px(style.rect.w))
            .h(px(style.rect.h))
            .rounded(px(14.))
            .bg(linear_gradient(
                135.,
                linear_color_stop(rgba(grad_a), 0.),
                linear_color_stop(rgba(grad_b), 1.),
            ))
            .border_1()
            .border_color(rgba(border))
            .hover(move |s| s.border_color(rgba(theme.accent)))
            .cursor_pointer()
            .px(px(12. * fs))
            .py(px(10. * fs))
            .flex()
            .items_center()
            .gap(px(10. * fs))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                app.staff.ws.selected_node_id = Some(node_id.clone());
                cx.notify();
            }))
            .child(
                div()
                    .size(px(28. * fs))
                    .flex_none()
                    .rounded(px(8.))
                    .bg(linear_gradient(
                        140.,
                        linear_color_stop(
                            rgba(if reached { theme.success } else { 0x8e7cf8ff }),
                            0.,
                        ),
                        linear_color_stop(
                            rgba(if reached { theme.success } else { 0x6fd3e8ff }),
                            1.,
                        ),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13. * fs))
                    .font_semibold()
                    .text_color(rgba(0x0b1220ff))
                    .child(if reached { "✓" } else { "★" }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px(9.5 * fs))
                            .font_semibold()
                            .text_color(rgba(if reached { theme.success } else { theme.accent }))
                            .child(t("staff.map.dest_kicker")),
                    )
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(12.5 * fs))
                            .font_semibold()
                            .text_color(rgba(theme.text_primary))
                            .child(node.title.clone()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(7.))
                    .py(px(2.))
                    .rounded_full()
                    .bg(rgba(with_alpha(
                        if reached { theme.success } else { theme.accent },
                        34,
                    )))
                    .text_size(px(10. * fs))
                    .font_semibold()
                    .text_color(rgba(if reached { theme.success } else { theme.accent }))
                    .child(badge_text),
            )
    }

    pub(super) fn render_map_node_card(
        &self,
        node: &MapNode,
        style: NodeCardStyle,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let pal = map_node_palette(theme, node.category, node.status, node.worker_state);
        let (cat_bg, cat_fg) = category_badge_colors(theme, node.category);
        let node_id = node.id.clone();
        let prefix = if style.horizontal { "h" } else { "v" };
        let elem_id = format!("staff-map-node-{prefix}-{}", node.id);
        let sel_id = format!("staff-map-node-{}", node.id);
        let fs = style.scale.clamp(FIT_MIN_SCALE, 1.0);
        let is_fog = node.category == MapNodeCategory::Fog && node.status != NodeStatus::Done;
        let fog_stripe_color = with_alpha(theme.accent_violet, 38);
        let border_col = if style.selected || style.highlighted {
            theme.accent
        } else {
            pal.border
        };
        let hop_text = if node.status == NodeStatus::Done {
            "✓".to_owned()
        } else {
            style
                .dist
                .map(|d| {
                    if d == 1 {
                        t("staff.map.hop_count_one").to_owned()
                    } else {
                        tf("staff.map.hop_count", &[("count", d.to_string())])
                    }
                })
                .unwrap_or_default()
        };
        let (actor_bg, actor_fg) = match node.actor {
            NodeActor::Ai => (with_alpha(theme.accent, 28), theme.accent),
            NodeActor::Hitl | NodeActor::Me => {
                (with_alpha(theme.accent_warm, 32), theme.accent_warm)
            }
        };
        let is_human_node = matches!(node.actor, NodeActor::Hitl | NodeActor::Me)
            && node.status != NodeStatus::Done
            && node.status != NodeStatus::Excluded;
        let has_worker = node.dispatch_id.is_some()
            || matches!(node.status, NodeStatus::Running | NodeStatus::WaitingHitl);
        let pet_mood = match node.status {
            NodeStatus::Running => Mood::Working,
            NodeStatus::WaitingHitl => Mood::Waiting,
            NodeStatus::Failed => Mood::Failed,
            NodeStatus::Done => Mood::Responded,
            _ => Mood::Idle,
        };

        div()
            .id(gpui::SharedString::from(elem_id))
            .debug_selector(move || sel_id.clone())
            .absolute()
            .left(px(style.rect.x))
            .top(px(style.rect.y))
            .w(px(style.rect.w))
            .h(px(style.rect.h))
            .rounded(px(12.))
            .bg(rgba(pal.fill))
            .border_1()
            .when(pal.dashed && !style.selected, |c| c.border_dashed())
            .border_color(rgba(border_col))
            .when(style.dimmed, |c| c.opacity(0.32))
            .hover(move |s| s.border_color(rgba(theme.accent)))
            .cursor_pointer()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                app.staff.ws.selected_node_id = Some(node_id.clone());
                cx.notify();
            }))
            .when(is_fog, |card| {
                card.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let local = LocalRect {
                                x: 6.0,
                                y: 6.0,
                                w: (f32::from(bounds.size.width) - 12.0).max(0.0),
                                h: (f32::from(bounds.size.height) - 12.0).max(0.0),
                            };
                            paint_fog_stripes(window, bounds.origin, local, fog_stripe_color);
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .when(is_human_node, |card| {
                // 内缩避开 12px 圆角弧段，防止 GPUI 矩形裁剪下左强调条刺穿卡片圆角。
                card.child(
                    div()
                        .absolute()
                        .left(px(3.))
                        .top(px(10.))
                        .bottom(px(10.))
                        .w(px(2.5))
                        .rounded_full()
                        .bg(rgba(theme.accent_warm)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl(px(if is_human_node { 12. * fs } else { 10. * fs }))
                    .pr(px(10. * fs))
                    .py(px(7. * fs))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap(px(3.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(div().size(px(6. * fs)).rounded_full().bg(rgba(pal.bar)))
                                    .child(
                                        div()
                                            .px(px(5.))
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(rgba(cat_bg))
                                            .text_size(px(9.5 * fs))
                                            .font_medium()
                                            .text_color(rgba(cat_fg))
                                            .child(category_label(node.category)),
                                    )
                                    .child(
                                        div()
                                            .px(px(4.))
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(rgba(actor_bg))
                                            .text_size(px(9. * fs))
                                            .font_semibold()
                                            .text_color(rgba(actor_fg))
                                            .child(actor_label(node.actor)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(9.5 * fs))
                                    .when(style.critical, |d| d.font_semibold())
                                    .text_color(rgba(if node.status == NodeStatus::Done {
                                        theme.success
                                    } else if style.critical {
                                        theme.accent
                                    } else {
                                        theme.text_tertiary
                                    }))
                                    .child(hop_text),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .text_size(px(11.5 * fs))
                            .font_semibold()
                            .line_height(gpui::relative(1.25))
                            .text_color(rgba(if node.status == NodeStatus::Done {
                                theme.text_secondary
                            } else if node.status == NodeStatus::Pending {
                                with_alpha(theme.text_primary, 200)
                            } else {
                                theme.text_primary
                            }))
                            .child(node.title.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.))
                            .child(div().flex().items_center().gap(px(4.)).when(
                                has_worker,
                                |row| {
                                    row.child(crate::island::pet(
                                        node.dispatch_id.as_deref().unwrap_or(&node.id),
                                        "claude",
                                        15.0 * fs,
                                        pet_mood,
                                        !self.motion.reduce_motion,
                                    ))
                                },
                            ))
                            .child(
                                div()
                                    .text_size(px(9.5 * fs))
                                    .font_medium()
                                    .text_color(rgba(pal.badge_fg))
                                    .child(if is_fog {
                                        t("staff.map.status_fog_ready")
                                    } else {
                                        node_status_label(node, style.hosted)
                                    }),
                            ),
                    ),
            )
    }
}

pub(super) fn category_label(cat: MapNodeCategory) -> &'static str {
    t(match cat {
        MapNodeCategory::Research => "staff.map.cat_research",
        MapNodeCategory::Grilling => "staff.map.cat_grilling",
        MapNodeCategory::Prototype => "staff.map.cat_prototype",
        MapNodeCategory::Execution => "staff.map.cat_execution",
        MapNodeCategory::Fog => "staff.map.cat_fog",
        MapNodeCategory::Destination => "staff.map.cat_destination",
    })
}

pub(super) fn actor_label(actor: NodeActor) -> &'static str {
    t(match actor {
        NodeActor::Ai => "staff.map.actor_ai",
        NodeActor::Hitl => "staff.map.actor_hitl",
        NodeActor::Me => "staff.map.actor_me",
    })
}

pub(super) fn node_status_label(node: &MapNode, hosted: bool) -> &'static str {
    if node.status == NodeStatus::Failed
        && node.failure_reason.as_deref() == Some("staff.map_worker.needs_check")
    {
        return t("staff.map_worker.needs_check");
    }
    if node.category == MapNodeCategory::Fog && node.status != NodeStatus::Done {
        return t("staff.map.status_fog");
    }
    if node.status == NodeStatus::Running
        && node.worker_state == Some(NodeWorkerState::FinishedPendingReview)
    {
        return if hosted {
            t("staff.map_worker.checking")
        } else {
            t("staff.map.status_pending_review")
        };
    }
    t(match node.status {
        NodeStatus::Pending => "staff.map.status_pending",
        NodeStatus::Ready => "staff.map.status_ready",
        NodeStatus::Running => "staff.map.status_running",
        NodeStatus::WaitingHitl => "staff.map.status_waiting_hitl",
        NodeStatus::Done => "staff.map.status_done",
        NodeStatus::Failed => "staff.map.status_failed",
        NodeStatus::Excluded => "staff.map.status_excluded",
    })
}
