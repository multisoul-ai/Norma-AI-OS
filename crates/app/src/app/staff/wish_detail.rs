//! 愿望详情空态卡与节点状态文案映射（不渲染 DAG 图表）。

use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Stateful};
use norma::protocol::{MapNode, MapNodeCategory, MessageIntent, NodeStatus, NodeWorkerState};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};

impl MultisoulApp {
    pub(super) fn render_wish_detail_empty(
        &self,
        wish: Option<norma::protocol::Wish>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let mut panel = div()
            .id("staff-wish-detail")
            .debug_selector(|| "staff-wish-detail".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(16.))
            .pb(px(48.))
            .gap(px(12.));
        if let Some(w) = wish {
            let me = w.owner == norma::protocol::WishOwner::Me;
            let done = w.status == norma::protocol::WishStatus::Done;
            let chat_id = w.id.clone();
            let toggle_id = w.id.clone();
            let project = w
                .project_name_snapshot
                .clone()
                .unwrap_or_else(|| t("staff.matter.no_project").to_owned());
            let wish_id = w.id.clone();
            let title = w.title.clone();
            let area_id = w.area_id.clone();
            let chart = Button::new("staff-map-chart-btn")
                .debug_selector(|| "staff-map-chart-btn".into())
                .custom(self.staff_primary_style(cx))
                .small()
                .h(px(34.))
                .px(px(16.))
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
                }));
            let card = div()
                .flex_none()
                .flex()
                .flex_col()
                .p(px(16.))
                .gap(px(12.))
                .rounded(px(14.))
                .border_1()
                .border_color(rgba(self.staff_line()))
                .bg(rgba(theme.panel))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .text_size(px(11.5))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(rgba(theme.text_secondary))
                                .child(project),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_color(rgba(if me { theme.accent_warm } else { theme.accent }))
                                .child(t(if me {
                                    "staff.wishes.owner_me"
                                } else {
                                    "staff.wishes.owner_agent"
                                })),
                        ),
                )
                .child(
                    div()
                        .text_size(px(15.))
                        .font_semibold()
                        .whitespace_normal()
                        .child(w.title),
                )
                .when_some(w.note.filter(|note| !note.is_empty()), |card, note| {
                    card.child(
                        div()
                            .whitespace_normal()
                            .text_size(px(12.))
                            .text_color(rgba(theme.text_secondary))
                            .child(note),
                    )
                })
                .child(
                    div()
                        .p(px(10.))
                        .rounded(px(10.))
                        .bg(rgba(self.staff_panel_subtle()))
                        .border_1()
                        .border_dashed()
                        .border_color(rgba(self.staff_line_strong()))
                        .whitespace_normal()
                        .text_size(px(12.))
                        .text_color(rgba(theme.text_secondary))
                        .child(t(if me {
                            "staff.wishes.personal_hint"
                        } else {
                            "staff.map.empty_hint"
                        })),
                )
                .when(!done, |card| card.child(chart))
                .child(
                    Button::new("staff-wish-chat")
                        .custom(self.staff_neutral_style(cx))
                        .small()
                        .h(px(32.))
                        .rounded_full()
                        .label(t("staff.wishes.discuss"))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.hand_wish_to_norma(chat_id.clone(), window, cx);
                        })),
                )
                .child(
                    Button::new("staff-wish-complete")
                        .custom(self.staff_button_style(false, cx))
                        .small()
                        .h(px(32.))
                        .rounded_full()
                        .label(t(if done {
                            "staff.wishes.menu_mark_open"
                        } else {
                            "staff.wishes.menu_mark_done"
                        }))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.user_request_toggle_wish(toggle_id.clone(), cx)
                        })),
                );
            panel = panel.child(card);
        }
        panel
    }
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
