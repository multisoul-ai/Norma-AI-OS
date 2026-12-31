//! The right-hand conversation is a projection of the same durable session.
//! The recipient travels with the turn, never with the currently visible row.
use super::*;
use gpui::{div, prelude::*, px, rgba, Div, ScrollHandle, Stateful, Window};
use norma::protocol::{KnowledgeMap, MapNode, MessageIntent, NodeActor, NodeStatus, TaskMessage};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::text as t;

#[derive(Default)]
pub(super) struct ThreadView {
    scroll: ScrollHandle,
    last: Option<(String, u64, usize)>,
    viewport: Option<gpui::Size<gpui::Pixels>>,
    pub(super) controls: bool,
    pub(super) review: bool,
}

fn message(text: String, mine: bool, bubble: u32) -> Div {
    div()
        .flex_none()
        .flex()
        .w_full()
        .when(mine, |d| d.justify_end().pl(px(24.)))
        .child(
            div()
                .min_w_0()
                .whitespace_normal()
                .when(mine, |d| {
                    d.px(px(12.)).py(px(9.)).rounded(px(14.)).bg(rgba(bubble))
                })
                .child(text),
        )
}

impl MultisoulApp {
    pub(super) fn open_matter_thread(&mut self, id: String, cx: &mut Context<Self>) {
        self.staff.matters.thread = Default::default();
        self.staff.matters.confirm = None;
        self.staff.ws.selected_node_id = Some(id);
        cx.notify();
    }

    pub(super) fn node_chat(
        &mut self,
        map: &KnowledgeMap,
        n: &MapNode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let failed = map.delivery.defects.contains(&n.id) && n.status == NodeStatus::Done;
        let status = if failed {
            t("staff.matter.failed_review")
        } else {
            super::wish_detail::node_status_label(n, map.host_schedule.is_some())
        };
        let target = MessageIntent::ExplainNode {
            wish_id: map.wish_id.clone(),
            map_id: map.id.clone(),
            node_id: n.id.clone(),
        };
        // Match the unstarted draft accepted by knowledge_map::draft::apply.
        // plan_actions also checks approval, scheduling and the focused snapshot.
        let editable = map.delivery.versions.is_empty()
            && n.category != norma::protocol::MapNodeCategory::Fog
            && self.staff.ws.chat_wish().is_some_and(|w| {
                w.id == map.wish_id && w.status == norma::protocol::WishStatus::Open
            })
            && map.nodes.iter().all(|node| {
                matches!(node.status, NodeStatus::Ready | NodeStatus::Pending)
                    && node.dispatch_id.is_none()
                    && node.pending_question_id.is_none()
                    && node.pending_proposal_id.is_none()
                    && node.worker_state.is_none()
            });
        let controls = self.staff.matters.thread.controls;
        let review = self.staff.matters.thread.review && map.delivery.blocked.is_some();
        let body = div()
            .id("matter-thread")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px(px(16.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(rgba(self.staff_line()))
                    .child(
                        div()
                            .font_semibold()
                            .text_size(px(16.))
                            .whitespace_normal()
                            .child(n.title.clone()),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(12.))
                            .text_color(rgba(theme.text_secondary))
                            .flex_wrap()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .when(n.status == NodeStatus::Done && !failed, |label| {
                                        label.text_color(rgba(theme.success))
                                    })
                                    .child(status),
                            )
                            .when(editable, |row| {
                                row.child(self.plan_actions(map, Some(&n.id), cx))
                            })
                            .child(
                                Button::new("thread-actions")
                                    .custom(self.staff_button_style(controls, cx))
                                    .xsmall()
                                    .label(t("staff.matter.controls"))
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        let view = &mut app.staff.matters.thread;
                                        view.controls = !view.controls;
                                        view.review = false;
                                        view.scroll.set_offset(Default::default());
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        let mut list = div()
            .id("thread-records")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.staff.matters.thread.scroll)
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .text_size(px(13.))
            .whitespace_normal();
        if review || controls {
            if let Some(reason) = &map.delivery.blocked {
                list = list.child(self.review_details(map, reason, cx));
            }
            let rounds = super::review_help::rounds(map);
            if rounds > 0 {
                list = list.child(
                    div()
                        .flex_none()
                        .text_color(rgba(theme.text_secondary))
                        .child(format!("{} {rounds}/2", t("staff.matter.correction"))),
                );
            }
        } else if failed {
            if let Some(reason) = map.delivery.defect_reasons.get(&n.id) {
                list = list.child(
                    message(reason.clone(), false, theme.panel_high)
                        .text_color(rgba(theme.accent_warm)),
                );
            }
        }
        if controls {
            list = list.child(self.render_map_worker_bar(map, window, cx));
        } else if map.delivery.target.as_ref().is_none_or(|id| id == &n.id) {
            list = list.children(self.confirm_session(window, map, cx));
        }
        if !n.question_or_goal.is_empty() {
            list = list.child(message(n.question_or_goal.clone(), false, theme.panel_high));
        }
        for r in map.delivery.changes.iter().filter(|r| r.node == n.id) {
            list = list.child(message(
                format!(
                    "{} · {} → {}",
                    t(if r.received.is_some() {
                        "staff.matter.received"
                    } else {
                        "staff.matter.saved"
                    }),
                    r.before,
                    r.after
                ),
                false,
                theme.panel_high,
            ));
        }
        if let Some(summary) = &n.resolution_summary {
            let label = if n.updated_by == norma::protocol::DecisionActor::Runtime
                && n.actor == NodeActor::Ai
            {
                "staff.matter.worker_summary"
            } else {
                "staff.map.resolution"
            };
            list = list.child(message(
                format!("{} · {summary}", t(label)),
                false,
                theme.panel_high,
            ));
        }
        if let Some(reason) = &n.failure_reason {
            list = list.child(
                message(reason.clone(), false, theme.panel_high)
                    .text_color(rgba(theme.accent_warm)),
            );
        }
        for (idx, path) in n.artifact_refs.iter().enumerate() {
            let row = div().flex_none().text_size(px(12.)).child(path.clone());
            if let Some(v) = map
                .delivery
                .versions
                .last()
                .filter(|v| v.files.contains_key(path))
            {
                let key = (v.revision, path.clone());
                list = list.child(
                    row.id(("thread-file", idx))
                        .underline()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(theme.panel_high)))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.staff.matters.preview = Some(key.clone());
                            cx.notify();
                        })),
                );
            } else {
                list = list.child(row);
            }
        }
        let ws = &self.staff.ws;
        let mut seq = 0;
        for record in ws
            .messages
            .iter()
            .filter(|r| r.intent.as_ref() == Some(&target))
        {
            seq = record.seq;
            match &record.message {
                TaskMessage::User { text } => {
                    let question = text
                        .split_once('\n')
                        .filter(|(h, _)| {
                            h.starts_with(t("staff.matter.explain")) && h.contains(" · ")
                        })
                        .map_or(text.as_str(), |(_, q)| q);
                    list = list.child(message(question.to_owned(), true, theme.panel_high))
                }
                TaskMessage::Staff(reply) => {
                    let text = reply.text();
                    list = list.child(message(
                        if text.is_empty() {
                            t("staff.response_failed").to_owned()
                        } else {
                            text.to_string()
                        },
                        false,
                        theme.panel_high,
                    ));
                }
                _ => {}
            }
        }
        let mut length = 0;
        if let Some(reply) = ws
            .streaming_reply
            .as_ref()
            .filter(|_| ws.explanation() == Some(&target))
        {
            let text = reply.text();
            length = text.len() + 1;
            list = list.child(message(
                if text.is_empty() {
                    t("staff.matter.answering").to_owned()
                } else {
                    text.to_string()
                },
                false,
                theme.panel_high,
            ));
        }
        for q in ws
            .pending_wake
            .queued_inputs
            .iter()
            .filter(|q| q.intent.as_ref() == Some(&target))
        {
            list = list
                .child(message(q.text.clone(), true, theme.panel_high))
                .child(t("staff.response_queued"));
        }
        if let Some(answers) = self.worker_answer(map, n) {
            list = list.child(answers);
        } else if seq == 0 && length == 0 && n.resolution_summary.is_none() {
            list = list.child(
                div()
                    .flex_none()
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.matter.no_turns")),
            );
        }
        let view = &mut self.staff.matters.thread;
        let last = (n.id.clone(), seq, length);
        // The handle still describes the previous layout. Follow its end across
        // reflow, but leave a reader who scrolled up at their chosen offset.
        let viewport = window.viewport_size();
        let resized = view.viewport.replace(viewport) != Some(viewport);
        let at_end = view.scroll.max_offset().y + view.scroll.offset().y <= px(1.);
        if !controls && !review && self.staff.matters.confirm.is_none() {
            let changed = view.last.as_ref() != Some(&last);
            let first_reply = view.last.is_none() && (seq != 0 || length != 0);
            if first_reply || (view.last.is_some() && at_end && (changed || resized)) {
                view.scroll.scroll_to_bottom();
            }
            view.last = Some(last);
        }
        body.child(list).child(self.follow_up(map, n, window, cx))
    }
}
