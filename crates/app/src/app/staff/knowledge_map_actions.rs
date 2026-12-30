//! 知识地图选中节点的分状态动作条（D23 去聊天回答、拨开迷雾、派发/重派、待验收兜底确认、排除/复原）。

use super::*;
use crate::app::brain_host::workspace_user_ops::UserMapNodeAction;
use gpui::{div, prelude::*, px, Div};
use norma::protocol::{
    KnowledgeMap, MapNode, MapNodeCategory, MessageIntent, NodeActor, NodeStatus, NodeWorkerState,
};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable,
};
use ui::i18n::{format as tf, text as t};

impl MultisoulApp {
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
                    .h(px(28.))
                    .px(px(12.))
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
                    .h(px(28.))
                    .px(px(12.))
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
            && map.host_schedule.is_none()
            && node.actor == NodeActor::Ai
            && node.category != MapNodeCategory::Destination
        {
            row = row.child(self.render_ai_dispatch_button(map, node, cx));
        } else if map.host_schedule.is_none()
            && node.status == NodeStatus::Running
            && node.worker_state == Some(NodeWorkerState::FinishedPendingReview)
        {
            let (m_id, n_id) = (map_id.clone(), node_id.clone());
            row = row.child(
                Button::new("staff-node-confirm-done")
                    .custom(self.staff_primary_style(cx))
                    .xsmall()
                    .h(px(28.))
                    .px(px(12.))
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
        } else if map.host_schedule.is_none()
            && !(map.automatic_delivery() && node.category == MapNodeCategory::Destination)
            && matches!(node.actor, NodeActor::Me | NodeActor::Hitl)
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
                    .h(px(28.))
                    .px(px(12.))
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

        if node.status == NodeStatus::Done
            && map
                .host_schedule
                .as_ref()
                .is_some_and(|s| s.control == norma::protocol::HostControl::AwaitingAcceptance)
        {
            return row.child(
                Button::new("staff-node-rework")
                    .custom(self.staff_neutral_style(cx))
                    .xsmall()
                    .h(px(28.))
                    .px(px(10.))
                    .rounded_full()
                    .label(t("staff.map_worker.rework"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.user_mutate_map_node(
                            map_id.clone(),
                            node_id.clone(),
                            UserMapNodeAction::Rework,
                            cx,
                        );
                    })),
            );
        }
        if brain::knowledge_map::hosted::editable(
            map,
            &node_id,
            node.status == NodeStatus::Excluded,
        )
        .is_err()
        {
            return row;
        }
        if node.status == NodeStatus::Excluded {
            let (m_id, n_id) = (map_id, node_id);
            row = row.child(
                Button::new("staff-node-restore")
                    .custom(self.staff_neutral_style(cx))
                    .xsmall()
                    .h(px(28.))
                    .px(px(10.))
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
                    .h(px(28.))
                    .px(px(10.))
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
                .h(px(28.))
                .px(px(12.))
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
        let map_id = map.id.clone();
        let node_id = node.id.clone();
        let focus_prompt = if node.question_or_goal.trim().is_empty() {
            format!("请聚焦处理节点「{}」并更新推进图状态。", node.title)
        } else {
            format!(
                "请聚焦处理节点「{}」：{}。完成后更新推进图状态并继续推进后续就绪 AI 节点。",
                node.title, node.question_or_goal
            )
        };
        Button::new("staff-node-dispatch")
            .debug_selector(|| "staff-node-dispatch".into())
            .custom(self.staff_primary_style(cx))
            .xsmall()
            .h(px(28.))
            .px(px(12.))
            .rounded_full()
            .label(if is_failed {
                t("staff.map_worker.action_retry_node")
            } else {
                t("staff.map_worker.action_focus_node")
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                // D5/D10 收口：单节点不再独立开画布卡，直接显式打断并引导本图唯一 ACP Worker 聚焦此节点。
                if let Err(err) = app.send_map_worker_instruction(
                    map_id.clone(),
                    focus_prompt.clone(),
                    true,
                    Some(node_id.clone()),
                    cx,
                ) {
                    app.staff.error = Some(error_message(err));
                } else {
                    app.staff.ws.map_worker_drawer_open = true;
                }
                cx.notify();
            }))
    }
}
