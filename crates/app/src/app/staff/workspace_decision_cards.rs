//! 中栏单会话交互式决策卡：建图推进授权卡（含智能体类型选择）与人工决策/验收关卡横幅。

pub(super) use super::matters::actionable_human_checkpoint;
use super::workspace_state::{StaffRightPaneMode, StaffRightTab};
use super::*;
use crate::app::brain_host::workspace_user_ops::UserMapNodeAction;
use gpui::{div, prelude::*, px, rgba, AnyElement, Div, Focusable};
use norma::protocol::{MapNodeCategory, NodeActor, NodeStatus};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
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
                    && matches!(n.actor, NodeActor::Hitl | NodeActor::Me)
                    && n.category != MapNodeCategory::Destination
            })
            .map(|n| n.title.clone())
            .collect();
        let selected_agent = self
            .staff
            .ws
            .approval_agent_draft
            .get(map_id)
            .cloned()
            .or_else(|| map.worker_config.as_ref().map(|c| c.backend.clone()))
            .or_else(|| map.default_agent.clone())
            .or_else(|| {
                self.installed_map_worker_backends()
                    .find(|b| map.host_schedule.is_none() || b.kind.slug() == "claude")
                    .map(|b| b.kind.slug().to_owned())
            })
            .unwrap_or_else(|| "claude".to_owned());
        let selected_model = self
            .staff
            .ws
            .approval_model_draft
            .get(map_id)
            .cloned()
            .flatten()
            .or_else(|| map.worker_config.as_ref().and_then(|c| c.model.clone()));
        let selected_effort = self
            .staff
            .ws
            .approval_effort_draft
            .get(map_id)
            .cloned()
            .flatten()
            .or_else(|| map.worker_config.as_ref().and_then(|c| c.effort.clone()));
        let plan = map.clone();
        let approved_goal = map.destination_summary.clone();
        let ws = self.desktop_workspace.active_id.clone()?;
        let approved_roots = self.map_project_roots(&ws, map);
        let roots_label = approved_roots
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(" · ");
        let roots_label = if roots_label.is_empty() {
            t("staff.matter.no_project").to_owned()
        } else {
            roots_label
        };
        let approve_wish = wish_id.to_owned();
        let approve_map = map_id.to_owned();
        let approve_agent = selected_agent.clone();
        let approve_model = selected_model;
        let approve_effort = selected_effort;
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
                    .text_size(px(12.))
                    .text_color(rgba(theme.text_primary))
                    .whitespace_normal()
                    .child(approved_goal.clone()),
            )
            .children(
                map.nodes
                    .iter()
                    .filter(|n| {
                        n.actor == NodeActor::Ai
                            && n.category != MapNodeCategory::Destination
                            && n.status != NodeStatus::Excluded
                    })
                    .map(|n| {
                        let id = n.id.clone();
                        let map_id = map.id.clone();
                        div()
                            .id(gpui::SharedString::from(format!("{id_prefix}-edit-{id}")))
                            .text_size(px(12.))
                            .whitespace_normal()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(theme.panel_high)))
                            .active(|s| s.bg(rgba(theme.graphite)))
                            .child(format!("{} · {}", n.title, n.question_or_goal))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.staff.ws.show_map_node(map_id.clone(), id.clone());
                                app.staff.matters.graph = false;
                                app.staff.ws.right_pane_open = true;
                                app.staff.ws.narrow_drawer_open =
                                    f32::from(window.viewport_size().width) < 1180.;
                                cx.notify();
                            }))
                    }),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.matter.edit_hint")),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.text_secondary))
                    .child(tf("staff.card.goal_projects", &[("roots", roots_label)])),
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

        if map.host_schedule.is_some() {
            card = card.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.map_worker.pilot")),
            );
        } else {
            card = card.child(
                div()
                    .text_size(px(11.5))
                    .whitespace_normal()
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.map_worker.scoped_notice")),
            );
        }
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

        if self.editing_plan(map) {
            return Some(card.child(t("staff.matter.finish_edit")).into_any_element());
        }
        if approved_roots.is_empty() {
            return Some(
                card.child(self.draft_project_picker(wish_id, map_id, cx))
                    .into_any_element(),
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
                                if app.staff.ws.maps.get(&approve_map).is_none_or(|m| {
                                    app.staff.matters.saving
                                        || app.editing_plan(m)
                                        || app.staff.ws.chat_wish().is_none_or(|w| {
                                            w.id != approve_wish
                                                || w.map_id.as_ref() != Some(&approve_map)
                                        })
                                        || m.revision != plan.revision
                                        || !m.same_plan(&plan)
                                        || m.execution_approved
                                        || m.wish_id != approve_wish
                                        || app.desktop_workspace.active_id.as_ref() != Some(&ws)
                                        || app.map_project_roots(&ws, m) != approved_roots
                                }) {
                                    return;
                                }
                                app.user_approve_map_execution(
                                    approve_wish.clone(),
                                    approve_map.clone(),
                                    approve_agent.clone(),
                                    approve_model.clone(),
                                    approve_effort.clone(),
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
        if !map.execution_approved
            || map
                .host_schedule
                .as_ref()
                .is_some_and(|s| s.control != norma::protocol::HostControl::AwaitingAcceptance)
        {
            return None;
        }
        if self
            .staff
            .ws
            .map_worker_runs
            .get(&map.id)
            .is_some_and(|run| {
                run.status.is_active()
                    || run.pause_reason.as_deref()
                        == Some(brain::lane::map_worker_continuation::PAUSE_REASON_USER)
            })
        {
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
