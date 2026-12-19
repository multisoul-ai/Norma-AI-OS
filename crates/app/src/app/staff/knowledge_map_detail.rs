//! 知识地图选中节点详情区与分状态快捷操作（派发、拨开迷雾、去聊天回答、兜底确认、排除/复原）。

use super::knowledge_map_canvas::{actor_label, category_label, node_status_label};
use super::workspace_state::NodeDispatchConfirm;
use super::*;
use crate::app::brain_host::workspace_user_ops::UserMapNodeAction;
use gpui::{div, prelude::*, px, rgba, Div, Stateful};
use norma::protocol::{
    KnowledgeMap, MapNode, MapNodeCategory, MessageIntent, NodeActor, NodeStatus, NodeWorkerState,
};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};

impl MultisoulApp {
    pub(super) fn render_map_node_detail(
        &self,
        map: &KnowledgeMap,
        node: &MapNode,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let pending_review = node.status == NodeStatus::Running
            && node.worker_state == Some(NodeWorkerState::FinishedPendingReview);

        let mut panel = div()
            .id("staff-map-detail")
            .debug_selector(|| "staff-map-detail".into())
            .flex_none()
            .border_t_1()
            .border_color(rgba(self.staff_line()))
            .bg(rgba(theme.panel_high))
            .px(px(12.))
            .py(px(10.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .font_semibold()
                            .child(node.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgba(theme.text_secondary))
                            .child(format!(
                                "{} · {} · {}",
                                category_label(node.category),
                                actor_label(node.actor),
                                node_status_label(node)
                            )),
                    ),
            );

        if !node.question_or_goal.trim().is_empty() {
            panel = panel.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgba(theme.text_secondary))
                    .child(node.question_or_goal.clone()),
            );
        }
        if pending_review {
            panel = panel.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.accent_violet))
                    .child(t("staff.map.pending_review_hint")),
            );
        }
        if node.status == NodeStatus::WaitingHitl || node.pending_question_id.is_some() {
            panel = panel.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.accent_warm))
                    .child(t("staff.map.waiting_hitl_hint")),
            );
        }
        if let Some(reason) = node.failure_reason.as_deref() {
            panel = panel.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.destructive))
                    .child(reason.to_owned()),
            );
        }
        if let Some(res) = node.resolution_summary.as_deref() {
            panel = panel.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.success))
                    .child(format!("{}: {res}", t("staff.map.resolution"))),
            );
        }
        if !node.artifact_refs.is_empty() {
            let mut links = div().flex().items_center().flex_wrap().gap(px(4.));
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
                    .custom(self.staff_link_style(cx))
                    .xsmall()
                    .h(px(22.))
                    .px(px(6.))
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

    pub(super) fn render_map_node_actions(
        &self,
        map: &KnowledgeMap,
        node: &MapNode,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = div().flex().items_center().flex_wrap().gap(px(6.));
        let map_id = map.id.clone();
        let node_id = node.id.clone();
        let has_question =
            node.status == NodeStatus::WaitingHitl || node.pending_question_id.is_some();

        // D23 硬性禁止：挂接未回答 Worker 问题的节点一律仅提供「去聊天回答」。
        if has_question {
            let anchor = node.anchor_message_seq;
            return row.child(
                Button::new("staff-node-go-answer")
                    .custom(self.staff_primary_style(cx))
                    .xsmall()
                    .h(px(26.))
                    .px(px(10.))
                    .rounded_full()
                    .label(t("staff.map.action_go_chat_answer"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.staff.ws.map_expanded = false;
                        app.staff.ws.narrow_drawer_open = false;
                        if let Some(seq) = anchor {
                            app.jump_to_workspace_message_seq(seq, cx);
                        }
                        cx.notify();
                    })),
            );
        }

        if node.category == MapNodeCategory::Fog && node.status != NodeStatus::Done {
            let (w_id, m_id, n_id) = (map.wish_id.clone(), map_id.clone(), node_id.clone());
            let title = node.title.clone();
            let area = node.area_id.clone();
            row = row.child(
                Button::new("staff-node-expand-fog")
                    .debug_selector(|| "staff-node-expand-fog".into())
                    .custom(self.staff_primary_style(cx))
                    .xsmall()
                    .h(px(26.))
                    .px(px(10.))
                    .rounded_full()
                    .label(t("staff.map.action_expand_fog"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let prompt = tf("staff.map.expand_fog_prompt", &[("title", title.clone())]);
                        app.send_workspace_staff_message(
                            prompt,
                            Some(MessageIntent::ExpandFog {
                                wish_id: w_id.clone(),
                                map_id: m_id.clone(),
                                fog_node_id: n_id.clone(),
                            }),
                            area.clone(),
                            cx,
                        );
                    })),
            );
        } else if matches!(node.status, NodeStatus::Ready | NodeStatus::Failed)
            && node.actor == NodeActor::Ai
            && node.category != MapNodeCategory::Destination
        {
            row = row.child(self.render_ai_dispatch_button(map, node, cx));
        } else if node.status == NodeStatus::Running
            && node.worker_state == Some(NodeWorkerState::FinishedPendingReview)
        {
            let (m_id, n_id) = (map_id.clone(), node_id.clone());
            row = row.child(
                Button::new("staff-node-confirm-done")
                    .custom(self.staff_primary_style(cx))
                    .xsmall()
                    .h(px(26.))
                    .px(px(10.))
                    .rounded_full()
                    .label(t("staff.map.action_confirm_done_fallback"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.user_mutate_map_node(
                            m_id.clone(),
                            n_id.clone(),
                            UserMapNodeAction::Complete(None),
                            cx,
                        );
                    })),
            );
        } else if matches!(node.actor, NodeActor::Me | NodeActor::Hitl)
            && !matches!(node.status, NodeStatus::Done | NodeStatus::Excluded)
        {
            let (m_id, n_id) = (map_id.clone(), node_id.clone());
            let label = if node.actor == NodeActor::Hitl {
                t("staff.map.action_mark_decided")
            } else {
                t("staff.map.action_mark_done")
            };
            row = row.child(
                Button::new("staff-node-complete")
                    .custom(self.staff_primary_style(cx))
                    .xsmall()
                    .h(px(26.))
                    .px(px(10.))
                    .rounded_full()
                    .label(label)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.user_mutate_map_node(
                            m_id.clone(),
                            n_id.clone(),
                            UserMapNodeAction::Complete(None),
                            cx,
                        );
                    })),
            );
        }

        if let Some((area_id, card_id)) = node.card_ref.clone() {
            row = row.child(
                Button::new("staff-node-locate")
                    .custom(self.staff_neutral_style(cx))
                    .xsmall()
                    .h(px(26.))
                    .px(px(9.))
                    .rounded_full()
                    .label(t("staff.map.action_locate_canvas"))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.staff.ws.map_expanded = false;
                        app.set_staff_mode(false, window, cx);
                        app.locate_desktop_agent(&area_id, card_id, window, cx);
                    })),
            );
        }

        if node.status == NodeStatus::Excluded {
            let (m_id, n_id) = (map_id, node_id);
            row = row.child(
                Button::new("staff-node-restore")
                    .custom(self.staff_neutral_style(cx))
                    .xsmall()
                    .h(px(26.))
                    .px(px(9.))
                    .rounded_full()
                    .label(t("staff.map.action_restore"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.user_mutate_map_node(
                            m_id.clone(),
                            n_id.clone(),
                            UserMapNodeAction::Restore,
                            cx,
                        );
                    })),
            );
        } else if node.category != MapNodeCategory::Destination && node.status != NodeStatus::Done {
            let (m_id, n_id) = (map_id, node_id);
            row = row.child(
                Button::new("staff-node-exclude")
                    .custom(self.staff_neutral_style(cx))
                    .xsmall()
                    .h(px(26.))
                    .px(px(9.))
                    .rounded_full()
                    .label(t("staff.map.action_exclude"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.user_mutate_map_node(
                            m_id.clone(),
                            n_id.clone(),
                            UserMapNodeAction::Exclude(None),
                            cx,
                        );
                    })),
            );
        }
        row
    }

    fn render_ai_dispatch_button(
        &self,
        map: &KnowledgeMap,
        node: &MapNode,
        cx: &mut Context<Self>,
    ) -> Button {
        if node.pending_proposal_id.is_some() {
            let anchor = node.anchor_message_seq;
            return Button::new("staff-node-go-proposal")
                .custom(self.staff_primary_style(cx))
                .xsmall()
                .h(px(26.))
                .px(px(10.))
                .rounded_full()
                .label(t("staff.map.action_go_chat_proposal"))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.staff.ws.map_expanded = false;
                    if let Some(seq) = anchor {
                        app.jump_to_workspace_message_seq(seq, cx);
                    }
                    cx.notify();
                }));
        }
        let is_failed = node.status == NodeStatus::Failed;
        let default_area = node
            .area_id
            .clone()
            .or_else(|| self.desktop_workspace.areas.first().map(|a| a.id.clone()))
            .unwrap_or_default();
        let confirm = NodeDispatchConfirm {
            map_id: map.id.clone(),
            node_id: node.id.clone(),
            node_title: node.title.clone(),
            area_id: default_area,
            agent: "claude".to_owned(),
            model: None,
            prompt: if node.question_or_goal.trim().is_empty() {
                node.title.clone()
            } else {
                format!("{}\n\n{}", node.title, node.question_or_goal)
            },
        };
        Button::new("staff-node-dispatch")
            .debug_selector(|| "staff-node-dispatch".into())
            .custom(self.staff_primary_style(cx))
            .xsmall()
            .h(px(26.))
            .px(px(10.))
            .rounded_full()
            .label(if is_failed {
                t("staff.map.action_redispatch")
            } else {
                t("staff.map.action_dispatch")
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                app.staff.ws.node_dispatch_confirm = Some(confirm.clone());
                cx.notify();
            }))
    }
}
