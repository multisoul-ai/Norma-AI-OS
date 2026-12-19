//! 右栏「决策记录」标签页：永久 `staff_decisions.jsonl` 账本、筛选、跳回对话、定位地图/画布与「以后这类先问我」。

use super::workspace_state::{DecisionFilter, StaffRightTab};
use super::*;
use brain::session_store::now_ms;
use gpui::{div, prelude::*, px, rgba, Div, Stateful, Window};
use norma::protocol::{DecisionRecord, DecisionState, PolicyRule};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::text as t;
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_decisions_tab(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let filter = self.staff.ws.decision_filter;
        let pulse_area = self.staff.ws.project_pulse_filter.clone();

        let pills = [
            (
                DecisionFilter::All,
                "staff-dec-filter-all",
                "staff.decisions.all",
            ),
            (
                DecisionFilter::Pending,
                "staff-dec-filter-pending",
                "staff.decisions.pending",
            ),
            (
                DecisionFilter::Autonomous,
                "staff-dec-filter-auto",
                "staff.decisions.autonomous",
            ),
            (
                DecisionFilter::Manual,
                "staff-dec-filter-manual",
                "staff.decisions.manual",
            ),
        ];
        let mut filter_bar = div()
            .flex_none()
            .px(px(10.))
            .py(px(8.))
            .border_b_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .items_center()
            .gap(px(4.));
        for (kind, id, key) in pills {
            let selected = filter == kind;
            filter_bar = filter_bar.child(
                Button::new(id)
                    .debug_selector(move || id.to_owned())
                    .custom(self.staff_button_style(selected, cx))
                    .xsmall()
                    .h(px(24.))
                    .px(px(8.))
                    .rounded_full()
                    .label(t(key))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.staff.ws.decision_filter = kind;
                        cx.notify();
                    })),
            );
        }

        let items: Vec<DecisionRecord> = self
            .staff
            .ws
            .decisions
            .iter()
            .filter(|d| {
                pulse_area
                    .as_deref()
                    .is_none_or(|area| d.area_id.as_deref() == Some(area))
                    && match filter {
                        DecisionFilter::All => true,
                        DecisionFilter::Pending => d.state == DecisionState::Pending,
                        DecisionFilter::Autonomous => d.autonomous,
                        DecisionFilter::Manual => !d.autonomous,
                    }
            })
            .cloned()
            .collect();

        let mut list = div()
            .id("staff-decisions-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.));

        if items.is_empty() {
            list = list.child(
                div()
                    .py(px(24.))
                    .px(px(12.))
                    .text_size(px(12.))
                    .text_center()
                    .text_color(rgba(theme.text_tertiary))
                    .child(t("staff.decisions.empty")),
            );
        } else {
            for rec in items {
                list = list.child(self.render_decision_card(&rec, cx));
            }
        }

        div()
            .id("staff-decisions-tab")
            .debug_selector(|| "staff-decisions-tab".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(filter_bar)
            .child(list)
    }

    fn render_decision_card(&self, rec: &DecisionRecord, cx: &mut Context<Self>) -> Div {
        let theme = self.staff_theme();
        let (state_key, state_color) = match rec.state {
            DecisionState::Pending => ("staff.decisions.state_pending", theme.accent_warm),
            DecisionState::Resolved => ("staff.decisions.state_resolved", theme.success),
            DecisionState::Info => ("staff.decisions.state_auto", theme.accent_cyan),
        };
        let mut actions = div().flex().items_center().flex_wrap().gap(px(6.));
        if let Some(seq) = rec.anchor_message_seq {
            let id = format!("staff-dec-chat-{}", rec.id);
            actions = actions.child(
                Button::new(gpui::SharedString::from(id))
                    .custom(self.staff_link_style(cx))
                    .xsmall()
                    .h(px(22.))
                    .px(px(6.))
                    .label(t("staff.decisions.jump_chat"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.staff.ws.map_expanded = false;
                        app.staff.ws.narrow_drawer_open = false;
                        app.jump_to_workspace_message_seq(seq, cx);
                    })),
            );
        }
        if let Some(map_ref) = rec.map_ref.clone() {
            let id = format!("staff-dec-map-{}", rec.id);
            actions = actions.child(
                Button::new(gpui::SharedString::from(id))
                    .custom(self.staff_link_style(cx))
                    .xsmall()
                    .h(px(22.))
                    .px(px(6.))
                    .label(t("staff.decisions.view_map"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.staff.ws.focused_map_id = Some(map_ref.map_id.clone());
                        app.staff.ws.selected_node_id = Some(map_ref.node_id.clone());
                        app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                        cx.notify();
                    })),
            );
        }
        if let (Some(area_id), Some(card_id)) = (rec.area_id.clone(), rec.card_id) {
            let id = format!("staff-dec-canvas-{}", rec.id);
            let area_loc = area_id.clone();
            actions = actions.child(
                Button::new(gpui::SharedString::from(id))
                    .custom(self.staff_link_style(cx))
                    .xsmall()
                    .h(px(22.))
                    .px(px(6.))
                    .label(t("staff.decisions.view_canvas"))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.staff.ws.map_expanded = false;
                        app.set_staff_mode(false, window, cx);
                        app.locate_desktop_agent(&area_loc, card_id, window, cx);
                    })),
            );
            let is_running = self
                .desktop_workspace
                .active_id
                .as_deref()
                .and_then(|ws| {
                    self.desktop_workspace
                        .sessions
                        .get(&(ws.to_owned(), area_id.clone()))
                })
                .is_some_and(|session| {
                    matches!(
                        session.read(cx).runtime.agent_task_state(card_id),
                        Some(
                            runtime::AgentTaskState::Thinking
                                | runtime::AgentTaskState::RunningTool { .. }
                                | runtime::AgentTaskState::WaitingApproval { .. }
                                | runtime::AgentTaskState::WaitingQuestion
                        )
                    )
                });
            if is_running {
                let stop_id = format!("staff-dec-stop-{}", rec.id);
                let area_stop = area_id.clone();
                actions = actions.child(
                    Button::new(gpui::SharedString::from(stop_id))
                        .custom(self.staff_danger_style(cx))
                        .xsmall()
                        .h(px(22.))
                        .px(px(7.))
                        .rounded_full()
                        .label(t("staff.decisions.stop_agent"))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(ws) = app.desktop_workspace.active_id.clone() {
                                if let Some(session) = app
                                    .desktop_workspace
                                    .sessions
                                    .get(&(ws, area_stop.clone()))
                                    .cloned()
                                {
                                    session.update(cx, |project, _| {
                                        project.interrupt_agent_by_user(card_id)
                                    });
                                }
                            }
                            cx.notify();
                        })),
                );
            }
        }
        if rec.autonomous {
            if let Some(policy_key) = rec.policy_key.clone() {
                let already =
                    self.staff.ws.policy_ask_overrides.contains(&policy_key)
                        || self.staff.ws.session_meta.as_ref().is_some_and(|m| {
                            m.policy_overrides.iter().any(|r| r.key == policy_key)
                        });
                let id = format!("staff-dec-policy-{}", rec.id);
                let key_clone = policy_key.clone();
                actions = actions.child(
                    Button::new(gpui::SharedString::from(id))
                        .custom(self.staff_button_style(already, cx))
                        .xsmall()
                        .h(px(22.))
                        .px(px(7.))
                        .rounded_full()
                        .label(if already {
                            t("staff.decisions.ask_saved")
                        } else {
                            t("staff.decisions.ask_next_time")
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.toggle_policy_ask_override(key_clone.clone(), cx);
                        })),
                );
            }
        }

        div()
            .p(px(10.))
            .rounded(px(10.))
            .bg(rgba(theme.panel_high))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded_full()
                            .bg(rgba(with_alpha(state_color, 34)))
                            .text_size(px(10.))
                            .text_color(rgba(state_color))
                            .child(t(state_key)),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgba(theme.text_tertiary))
                            .child(rec.project_name.clone()),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .font_medium()
                    .child(localized_decision_title(&rec.title)),
            )
            .when(!rec.detail.trim().is_empty(), |card| {
                card.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgba(theme.text_secondary))
                        .child(localized_decision_detail(&rec.detail)),
                )
            })
            .child(actions)
    }

    fn toggle_policy_ask_override(&mut self, key: String, cx: &mut Context<Self>) {
        if self.staff.ws.policy_ask_overrides.contains(&key) {
            return;
        }
        self.staff.ws.policy_ask_overrides.insert(key.clone());
        let rule = PolicyRule {
            id: format!("pol-{}", uuid::Uuid::new_v4().simple()),
            label: key.clone(),
            key,
            created_at_ms: now_ms(),
        };
        if let Some(meta) = self.staff.ws.session_meta.as_mut() {
            if !meta.policy_overrides.iter().any(|r| r.key == rule.key) {
                meta.policy_overrides.push(rule);
            }
            let updated = meta.clone();
            if let Some(store) = self.workspace_session_store() {
                cx.background_executor()
                    .spawn(async move {
                        let _ = store.save_session(&updated);
                    })
                    .detach();
            }
        }
        cx.notify();
    }
}

pub(super) fn localized_decision_title(raw: &str) -> String {
    match raw {
        "milestone:create" => t("staff.decisions.milestone_create").to_owned(),
        "milestone:expand_fog" => t("staff.decisions.milestone_expand_fog").to_owned(),
        "milestone:exclude" => t("staff.decisions.milestone_exclude").to_owned(),
        other => other.to_owned(),
    }
}

fn localized_decision_detail(raw: &str) -> String {
    if let Some(rev) = raw.strip_prefix("rev=") {
        return ui::i18n::format("staff.decisions.detail_rev", &[("rev", rev.to_owned())]);
    }
    if let Some(count) = raw.strip_prefix("nodes=") {
        return ui::i18n::format(
            "staff.decisions.detail_nodes",
            &[("count", count.to_owned())],
        );
    }
    raw.to_owned()
}
