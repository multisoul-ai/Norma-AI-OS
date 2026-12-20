//! 永久决策记录单条卡片（3px 语义边条、HH:MM 时间戳、可折叠「为什么」与可逆策略开关）。

use super::workspace_state::StaffRightTab;
use super::*;
use crate::app::brain_host::workspace_stream::format_hhmm;
use brain::session_store::now_ms;
use gpui::{div, prelude::*, px, rgba, Div, Stateful};
use norma::protocol::{DecisionActor, DecisionRecord, DecisionState, PolicyRule};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_decision_card(
        &self,
        rec: DecisionRecord,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let (state_key, state_color) = match rec.state {
            DecisionState::Pending => ("staff.decisions.state_pending", theme.accent_warm),
            DecisionState::Resolved => ("staff.decisions.state_resolved", theme.success),
            DecisionState::Info => ("staff.decisions.state_auto", theme.accent_cyan),
        };
        let strip_color = match (rec.state, rec.actor) {
            (DecisionState::Pending, _) => theme.accent_warm,
            (_, DecisionActor::User) => theme.accent,
            (_, DecisionActor::Staff) => theme.accent_violet,
            (_, DecisionActor::Approval) => theme.success,
            (_, DecisionActor::MainBrain) => theme.accent_cyan,
            (_, DecisionActor::Runtime) => theme.text_tertiary,
        };
        let mut actions = div().flex().items_center().flex_wrap().gap(px(5.));
        if let Some(seq) = rec.anchor_message_seq {
            let btn_id = format!("staff-dec-chat-{}", rec.id);
            actions = actions.child(
                Button::new(gpui::SharedString::from(btn_id))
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
        if let Some(mref) = rec
            .map_ref
            .clone()
            .filter(|r| !self.staff.ws.is_map_wish_archived(&r.map_id))
        {
            let (map_id, node_id) = (mref.map_id, mref.node_id);
            let btn_id = format!("staff-dec-map-{}", rec.id);
            actions = actions.child(
                Button::new(gpui::SharedString::from(btn_id))
                    .custom(self.staff_link_style(cx))
                    .xsmall()
                    .h(px(22.))
                    .px(px(6.))
                    .label(t("staff.decisions.view_map"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.staff.ws.focused_map_id = Some(map_id.clone());
                        app.staff.ws.selected_node_id = Some(node_id.clone());
                        app.staff
                            .ws
                            .mark_nodes_highlighted(&map_id, std::slice::from_ref(&node_id));
                        app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                        cx.notify();
                    })),
            );
        }
        if let (Some(area_id), Some(card_id)) = (rec.area_id.clone(), rec.card_id) {
            let btn_id = format!("staff-dec-canvas-{}", rec.id);
            let stop_area = area_id.clone();
            actions = actions.child(
                Button::new(gpui::SharedString::from(btn_id))
                    .custom(self.staff_link_style(cx))
                    .xsmall()
                    .h(px(22.))
                    .px(px(6.))
                    .label(t("staff.decisions.view_canvas"))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.staff.ws.map_expanded = false;
                        app.set_staff_mode(false, window, cx);
                        app.locate_desktop_agent(&area_id, card_id, window, cx);
                    })),
            );
            let card_running = self
                .desktop_workspace
                .active_id
                .as_deref()
                .is_some_and(|ws| {
                    self.desktop_workspace
                        .sessions
                        .get(&(ws.to_owned(), stop_area.clone()))
                        .is_some_and(|entity| {
                            matches!(
                                entity.read(cx).runtime.agent_task_state(card_id),
                                Some(
                                    runtime::AgentTaskState::Thinking
                                        | runtime::AgentTaskState::RunningTool { .. }
                                        | runtime::AgentTaskState::WaitingApproval { .. }
                                        | runtime::AgentTaskState::WaitingQuestion
                                )
                            )
                        })
                });
            if card_running {
                let stop_id = format!("staff-dec-stop-{}", rec.id);
                actions = actions.child(
                    Button::new(gpui::SharedString::from(stop_id))
                        .custom(self.staff_danger_style(cx))
                        .xsmall()
                        .h(px(22.))
                        .px(px(7.))
                        .rounded(px(5.))
                        .label(t("staff.decisions.stop_agent"))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(ws) = app.desktop_workspace.active_id.clone() {
                                if let Some(entity) = app
                                    .desktop_workspace
                                    .sessions
                                    .get(&(ws, stop_area.clone()))
                                    .cloned()
                                {
                                    entity.update(cx, |project, cx| {
                                        project.interrupt_agent_by_user(card_id);
                                        cx.notify();
                                    });
                                }
                            }
                            cx.notify();
                        })),
                );
            }
        }
        if let Some(key) = rec.policy_key.clone() {
            let asked = self.staff.ws.policy_ask_overrides.contains(&key);
            let btn_id = format!("staff-dec-ask-{}", rec.id);
            actions = actions.child(
                Button::new(gpui::SharedString::from(btn_id))
                    .custom(self.staff_button_style(asked, cx))
                    .xsmall()
                    .h(px(22.))
                    .px(px(7.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(rgba(if asked {
                        with_alpha(theme.accent_warm, 120)
                    } else {
                        self.staff_line()
                    }))
                    .label(if asked {
                        t("staff.decisions.ask_saved")
                    } else {
                        t("staff.decisions.ask_next_time")
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.toggle_policy_ask_override(key.clone(), cx);
                    })),
            );
        }

        let why_open = self.staff.ws.expanded_decision_why.contains(&rec.id);
        let has_detail = !rec.detail.trim().is_empty();
        let why_id = rec.id.clone();

        div()
            .id(gpui::SharedString::from(format!(
                "staff-dec-card-{}",
                rec.id
            )))
            .flex_none()
            .rounded(px(12.))
            .bg(rgba(theme.panel))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .overflow_hidden()
            .flex()
            .child(div().w(px(3.)).flex_none().bg(rgba(strip_color)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(11.))
                    .py(px(9.))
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
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(rgba(theme.text_tertiary))
                                            .child(format_hhmm(rec.at_ms)),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.))
                                            .py(px(1.))
                                            .rounded(px(5.))
                                            .bg(rgba(with_alpha(state_color, 34)))
                                            .text_size(px(10.))
                                            .font_semibold()
                                            .text_color(rgba(state_color))
                                            .child(t(state_key)),
                                    ),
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
                            .text_color(rgba(theme.text_primary))
                            .child(localized_decision_title(&rec.title)),
                    )
                    .when(has_detail, |card| {
                        let detail_text = localized_decision_detail(&rec.detail);
                        card.child(
                            div()
                                .flex()
                                .items_start()
                                .justify_between()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(11.5))
                                        .text_color(rgba(theme.text_secondary))
                                        .child(detail_text),
                                )
                                .when(rec.autonomous, |r| {
                                    let toggle_id = format!("staff-dec-why-{why_id}");
                                    r.child(
                                        Button::new(gpui::SharedString::from(toggle_id))
                                            .custom(self.staff_button_style(false, cx))
                                            .xsmall()
                                            .flex_none()
                                            .h(px(20.))
                                            .px(px(5.))
                                            .label(format!(
                                                "{} {}",
                                                t("staff.decisions.why_toggle"),
                                                if why_open { "▴" } else { "▾" }
                                            ))
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                if !app
                                                    .staff
                                                    .ws
                                                    .expanded_decision_why
                                                    .remove(&why_id)
                                                {
                                                    app.staff
                                                        .ws
                                                        .expanded_decision_why
                                                        .insert(why_id.clone());
                                                }
                                                cx.notify();
                                            })),
                                    )
                                }),
                        )
                        .when(why_open, |c| {
                            let policy = rec.policy_key.as_deref().unwrap_or("default-autonomy");
                            c.child(
                                div()
                                    .px(px(8.))
                                    .py(px(6.))
                                    .rounded(px(7.))
                                    .bg(rgba(self.staff_panel_subtle()))
                                    .text_size(px(11.))
                                    .text_color(rgba(theme.text_secondary))
                                    .child(tf(
                                        "staff.decisions.why_rationale",
                                        &[
                                            ("project", rec.project_name.clone()),
                                            ("policy", policy.to_owned()),
                                        ],
                                    )),
                            )
                        })
                    })
                    .child(actions),
            )
    }

    fn toggle_policy_ask_override(&mut self, key: String, cx: &mut Context<Self>) {
        let added = if self.staff.ws.policy_ask_overrides.remove(&key) {
            false
        } else {
            self.staff.ws.policy_ask_overrides.insert(key.clone());
            true
        };
        if let Some(meta) = self.staff.ws.session_meta.as_mut() {
            if added {
                if !meta.policy_overrides.iter().any(|r| r.key == key) {
                    meta.policy_overrides.push(PolicyRule {
                        id: format!("pol-{}", uuid::Uuid::new_v4().simple()),
                        label: key.clone(),
                        key,
                        created_at_ms: now_ms(),
                    });
                }
            } else {
                meta.policy_overrides.retain(|r| r.key != key);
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
        return tf("staff.decisions.detail_rev", &[("rev", rev.to_owned())]);
    }
    if let Some(count) = raw.strip_prefix("nodes=") {
        return tf(
            "staff.decisions.detail_nodes",
            &[("count", count.to_owned())],
        );
    }
    raw.to_owned()
}
