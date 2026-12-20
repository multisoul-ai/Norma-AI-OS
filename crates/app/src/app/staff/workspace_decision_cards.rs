//! 中栏单会话交互式决策卡：建图推进授权卡（含智能体类型选择）与人工决策/验收关卡横幅。

use super::workspace_state::{StaffRightPaneMode, StaffRightTab};
use super::*;
use crate::app::brain_host::workspace_user_ops::UserMapNodeAction;
use brain::knowledge_map::compute_metrics;
use gpui::{div, prelude::*, px, rgba, AnyElement, Div, Focusable};
use norma::protocol::{KnowledgeMap, MapNode, MapNodeCategory, NodeActor, NodeStatus};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    /// 收集当前工作空间可选的智能体类型（保留内置引擎并追加已启用的具名智能体）。
    pub(super) fn workspace_selectable_agents(&self, cx: &gpui::App) -> Vec<String> {
        let mut out: Vec<String> = ["claude", "codex", "opencode", "antigravity"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let Some(ws_id) = self.desktop_workspace.active_id.as_deref() else {
            return out;
        };
        for ((s_ws, _), entity) in &self.desktop_workspace.sessions {
            if s_ws != ws_id {
                continue;
            }
            for entry in entity.read(cx).agent_roster_for_provider() {
                if entry.enabled && !out.iter().any(|a| a.eq_ignore_ascii_case(&entry.name)) {
                    out.push(entry.name);
                }
            }
        }
        out
    }

    pub(super) fn render_agent_choice_pills(
        &self,
        draft_key: String,
        selected: &str,
        id_prefix: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.staff_theme();
        let agents = self.workspace_selectable_agents(cx);
        let mut row = div().flex().items_center().flex_wrap().gap(px(5.)).child(
            div()
                .text_size(px(11.))
                .text_color(rgba(theme.text_secondary))
                .child(t("staff.card.agent_picker")),
        );
        for agent in agents {
            let is_selected = agent.eq_ignore_ascii_case(selected);
            let key = draft_key.clone();
            let chosen = agent.clone();
            let btn_id = format!("{id_prefix}-agent-{}", agent.to_lowercase());
            let sel = btn_id.clone();
            row = row.child(
                Button::new(gpui::SharedString::from(btn_id))
                    .debug_selector(move || sel.clone())
                    .custom(self.staff_button_style(is_selected, cx))
                    .xsmall()
                    .h(px(23.))
                    .px(px(8.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(if is_selected {
                        self.staff_selected_line()
                    } else {
                        self.staff_line()
                    }))
                    .label(agent)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.staff
                            .ws
                            .approval_agent_draft
                            .insert(key.clone(), chosen.clone());
                        cx.notify();
                    })),
            );
        }
        row
    }

    /// 拆解知识地图后紧跟在聊天流中的决策卡：确认是否同意由 Norma 持续自动推进，并可先选智能体类型。
    pub(super) fn render_goal_approval_card(
        &self,
        map_id: &str,
        wish_id: &str,
        index: usize,
        pos: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.staff.ws.is_map_wish_archived(map_id) {
            return None;
        }
        let map = self.staff.ws.maps.get(map_id)?;
        let theme = self.staff_theme();
        if map.execution_approved {
            let agent = map.default_agent.as_deref().unwrap_or("claude");
            return Some(
                div()
                    .id(gpui::SharedString::from(format!(
                        "staff-goal-approved-{index}-{pos}"
                    )))
                    .debug_selector(|| "staff-goal-approved-banner".into())
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(12.))
                    .bg(rgba(with_alpha(theme.success, 20)))
                    .border_1()
                    .border_color(rgba(with_alpha(theme.success, 90)))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .font_medium()
                    .text_color(rgba(theme.success))
                    .child(tf(
                        "staff.card.goal_approved_status",
                        &[("agent", agent.to_owned())],
                    ))
                    .into_any_element(),
            );
        }

        let ai_count = map
            .nodes
            .iter()
            .filter(|n| {
                n.actor == NodeActor::Ai
                    && n.category != MapNodeCategory::Destination
                    && n.status != NodeStatus::Excluded
            })
            .count();
        let human_titles: Vec<String> = map
            .nodes
            .iter()
            .filter(|n| {
                n.status != NodeStatus::Excluded
                    && (matches!(n.actor, NodeActor::Hitl | NodeActor::Me)
                        || n.category == MapNodeCategory::Destination)
            })
            .map(|n| n.title.clone())
            .collect();
        let selected_agent = self
            .staff
            .ws
            .approval_agent_draft
            .get(map_id)
            .cloned()
            .or_else(|| map.default_agent.clone())
            .unwrap_or_else(|| "claude".to_owned());
        let approve_wish = wish_id.to_owned();
        let approve_map = map_id.to_owned();
        let approve_agent = selected_agent.clone();
        let id_prefix = format!("staff-goal-approve-{index}-{pos}");

        let mut card = div()
            .id(gpui::SharedString::from(format!("{id_prefix}-card")))
            .debug_selector(|| "staff-goal-approval-card".into())
            .px(px(14.))
            .py(px(12.))
            .rounded(px(14.))
            .bg(rgba(theme.panel_high))
            .border_1()
            .border_color(rgba(with_alpha(theme.accent_warm, 120)))
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(
                        div()
                            .px(px(7.))
                            .py(px(1.5))
                            .rounded_full()
                            .bg(rgba(with_alpha(theme.accent_warm, 32)))
                            .text_size(px(10.5))
                            .font_semibold()
                            .text_color(rgba(theme.accent_warm))
                            .child(t("staff.your_decision")),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_semibold()
                            .text_color(rgba(theme.text_primary))
                            .child(t("staff.card.goal_approve_title")),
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
                            .px(px(8.))
                            .py(px(2.5))
                            .rounded(px(7.))
                            .bg(rgba(with_alpha(theme.accent, 24)))
                            .text_size(px(11.))
                            .font_medium()
                            .text_color(rgba(theme.accent))
                            .child(tf(
                                "staff.card.goal_ai_summary",
                                &[("count", ai_count.to_string())],
                            )),
                    )
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(2.5))
                            .rounded(px(7.))
                            .bg(rgba(with_alpha(theme.accent_warm, 24)))
                            .text_size(px(11.))
                            .font_medium()
                            .text_color(rgba(theme.accent_warm))
                            .child(tf(
                                "staff.card.goal_human_summary",
                                &[("count", human_titles.len().to_string())],
                            )),
                    ),
            );

        if !human_titles.is_empty() {
            let preview = human_titles
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            card = card.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgba(theme.text_secondary))
                    .child(tf(
                        "staff.card.goal_human_checkpoints",
                        &[("items", preview)],
                    )),
            );
        }

        card = card
            .child(self.render_agent_choice_pills(
                map_id.to_owned(),
                &selected_agent,
                &id_prefix,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        Button::new(gpui::SharedString::from(format!("{id_prefix}-confirm")))
                            .debug_selector(|| "staff-goal-approve-btn".into())
                            .custom(self.staff_primary_style(cx))
                            .small()
                            .h(px(30.))
                            .px(px(14.))
                            .rounded_full()
                            .label(t("staff.card.goal_approve_cta"))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.user_approve_map_execution(
                                    approve_wish.clone(),
                                    approve_map.clone(),
                                    approve_agent.clone(),
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new(gpui::SharedString::from(format!("{id_prefix}-adjust")))
                            .custom(self.staff_neutral_style(cx))
                            .small()
                            .h(px(30.))
                            .px(px(12.))
                            .rounded_full()
                            .label(t("staff.card.goal_adjust_cta"))
                            .on_click(cx.listener(|app, _, window, cx| {
                                if let Some(input) = app.staff.input.as_ref() {
                                    window.focus(&input.focus_handle(cx), cx);
                                }
                            })),
                    ),
            );

        Some(card.into_any_element())
    }

    /// 当已同意推进的地图到达人工决策/验收关卡时，在输入框上方直接推送决策卡供用户拍板并自动续推。
    pub(super) fn render_hitl_checkpoint_banner(&self, cx: &mut Context<Self>) -> Option<Div> {
        let map = self.staff.ws.focused_map()?;
        if !map.execution_approved {
            return None;
        }
        let (node, is_dest) = actionable_human_checkpoint(map)?;
        let theme = self.staff_theme();
        let (map_id, node_id) = (map.id.clone(), node.id.clone());
        let (view_map_id, view_node_id) = (map.id.clone(), node.id.clone());
        let badge = if is_dest {
            t("staff.card.dest_accept_badge")
        } else {
            t("staff.card.hitl_gate_badge")
        };
        let cta = if is_dest {
            t("staff.card.dest_accept_cta")
        } else {
            t("staff.card.hitl_approve_cta")
        };

        Some(
            div().flex_none().px(px(20.)).pb(px(6.)).child(
                div()
                    .id("staff-hitl-decision-card")
                    .debug_selector(|| "staff-hitl-decision-card".into())
                    .max_w(px(760.))
                    .mx_auto()
                    .px(px(14.))
                    .py(px(11.))
                    .rounded(px(14.))
                    .bg(rgba(theme.panel_high))
                    .border_1()
                    .border_color(rgba(with_alpha(theme.accent_warm, 130)))
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(rgba(with_alpha(theme.accent_warm, 34)))
                                    .text_size(px(10.5))
                                    .font_semibold()
                                    .text_color(rgba(theme.accent_warm))
                                    .child(badge),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_semibold()
                                    .text_color(rgba(theme.text_primary))
                                    .child(node.title.clone()),
                            ),
                    )
                    .when(!node.question_or_goal.trim().is_empty(), |card| {
                        card.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgba(theme.text_secondary))
                                .child(node.question_or_goal.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(
                                Button::new("staff-hitl-confirm-btn")
                                    .debug_selector(|| "staff-hitl-confirm-btn".into())
                                    .custom(self.staff_primary_style(cx))
                                    .small()
                                    .h(px(28.))
                                    .px(px(13.))
                                    .rounded_full()
                                    .label(cta)
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.user_mutate_map_node(
                                            map_id.clone(),
                                            node_id.clone(),
                                            UserMapNodeAction::Complete(None),
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("staff-hitl-locate-map")
                                    .custom(self.staff_neutral_style(cx))
                                    .small()
                                    .h(px(28.))
                                    .px(px(11.))
                                    .rounded_full()
                                    .label(t("staff.chat.view_on_map"))
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.staff.ws.focused_map_id = Some(view_map_id.clone());
                                        app.staff.ws.selected_node_id = Some(view_node_id.clone());
                                        app.switch_staff_right_mode(StaffRightPaneMode::Staff, cx);
                                        app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                                        if f32::from(window.viewport_size().width) < 1180.0 {
                                            app.staff.ws.narrow_drawer_open = true;
                                        } else {
                                            app.staff.ws.right_pane_open = true;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            ),
        )
    }
}

pub(super) fn actionable_human_checkpoint(map: &KnowledgeMap) -> Option<(&MapNode, bool)> {
    if let Some(node) = map.nodes.iter().find(|n| {
        matches!(n.actor, NodeActor::Hitl | NodeActor::Me)
            && n.category != MapNodeCategory::Destination
            && matches!(n.status, NodeStatus::Ready | NodeStatus::WaitingHitl)
            && n.pending_question_id.is_none()
    }) {
        return Some((node, false));
    }
    let metrics = compute_metrics(map);
    if metrics.remaining_count == 0 && metrics.fog_count == 0 {
        if let Some(dest) = map.nodes.iter().find(|n| {
            n.id == map.destination_id
                && n.status != NodeStatus::Done
                && n.status != NodeStatus::Excluded
        }) {
            return Some((dest, true));
        }
    }
    None
}
