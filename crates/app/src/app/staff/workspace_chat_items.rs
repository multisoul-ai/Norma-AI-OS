//! 中栏工作空间单会话消息项渲染（用户气泡、Norma 头像流式回复、地图更新胶囊与 Worker 卡片）。

use super::messages::{
    render_workspace_process, render_workspace_user_bubble, staff_byline_with_time, tokens,
};
use super::*;
use crate::app::brain_host::workspace_stream::format_hhmm;
use brain::session_store::segments::SessionMessageRecord;
use gpui::{div, prelude::*, px, relative, rgba, AnyElement, ClipboardItem, Window};
use norma::protocol::{ReplyStatus, StaffPart, StaffReply, TaskMessage, WorkerOutcome};
use runtime::island::bloub::Mood;
use ui::component::{
    button::{Button, ButtonVariants},
    spinner::Spinner,
    Icon, IconName, Sizable, StyledExt,
};
use ui::i18n::text as t;
use ui::icons::with_alpha;

struct ReplyRenderMeta {
    time_label: Option<String>,
    index: usize,
    highlighted: bool,
    dimmed: bool,
}

impl MultisoulApp {
    pub(super) fn render_workspace_message_item(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(record) = self.staff.ws.messages.get(index) {
            return self.render_session_record(record, index, window, cx);
        }
        if let Some(reply) = self.staff.ws.streaming_reply.as_ref() {
            let meta = ReplyRenderMeta {
                time_label: None,
                index,
                highlighted: false,
                dimmed: false,
            };
            return self.render_workspace_staff_reply(reply, meta, window, cx);
        }
        div().into_any_element()
    }

    fn render_session_record(
        &self,
        record: &SessionMessageRecord,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.staff_theme();
        let highlighted = self.staff.ws.is_message_highlighted(record.seq);
        let dimmed = self
            .staff
            .ws
            .project_pulse_filter
            .as_deref()
            .is_some_and(|filter| record.area_id.as_deref().is_some_and(|a| a != filter));
        let time_label = Some(format_hhmm(record.at_ms));
        match &record.message {
            TaskMessage::User { text } => div()
                .flex_none()
                .w_full()
                .py(px(10.))
                .flex()
                .justify_center()
                .when(dimmed, |d| d.opacity(0.28))
                .child(render_workspace_user_bubble(
                    self,
                    index,
                    text,
                    highlighted,
                    window,
                    cx,
                ))
                .into_any_element(),
            TaskMessage::Staff(reply) => {
                let meta = ReplyRenderMeta {
                    time_label,
                    index,
                    highlighted,
                    dimmed,
                };
                self.render_workspace_staff_reply(reply, meta, window, cx)
            }
            TaskMessage::WorkerFinished {
                dispatch_id,
                outcome,
                text,
                ..
            } => {
                let project_tag = record.area_id.as_deref().and_then(|aid| {
                    self.desktop_workspace
                        .areas
                        .iter()
                        .find(|a| a.id == aid)
                        .map(|a| a.display_name.clone())
                });
                self.render_workspace_worker_result(
                    (dispatch_id, project_tag.as_deref(), *outcome, text),
                    index,
                    dimmed,
                    window,
                    cx,
                )
            }
            TaskMessage::WorkerNeedsAttention { dispatch_id, .. } => div()
                .w_full()
                .py(px(6.))
                .flex()
                .justify_center()
                .when(dimmed, |d| d.opacity(0.28))
                .child(
                    div()
                        .w(px(tokens::READING_WIDTH))
                        .flex_shrink_1()
                        .min_w_0()
                        .px(px(14.))
                        .py(px(10.))
                        .rounded(px(14.))
                        .bg(rgba(with_alpha(theme.accent_warm, 22)))
                        .border_1()
                        .border_color(rgba(with_alpha(theme.accent_warm, 90)))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(crate::island::pet(
                            dispatch_id,
                            "claude",
                            22.0,
                            Mood::Waiting,
                            !self.motion.reduce_motion,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.))
                                .text_color(rgba(theme.text_primary))
                                .child(t("staff.worker_needs_attention_short")),
                        ),
                )
                .into_any_element(),
            _ => div().into_any_element(),
        }
    }

    fn render_workspace_worker_result(
        &self,
        data: (&str, Option<&str>, WorkerOutcome, &str),
        index: usize,
        dimmed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (worker_id, project_tag, outcome, text) = data;
        let theme = self.staff_theme();
        let (badge_col, mood) = match outcome {
            WorkerOutcome::Succeeded => (theme.success, Mood::Responded),
            WorkerOutcome::Failed | WorkerOutcome::Unavailable => (theme.destructive, Mood::Failed),
            WorkerOutcome::Interrupted => (theme.accent_warm, Mood::Idle),
        };
        crate::app::staff::register_link_target(window, cx);
        div()
            .w_full()
            .py(px(8.))
            .flex()
            .justify_center()
            .when(dimmed, |d| d.opacity(0.28))
            .child(
                div()
                    .w(px(tokens::READING_WIDTH))
                    .flex_shrink_1()
                    .min_w_0()
                    .px(px(16.))
                    .py(px(12.))
                    .rounded(px(16.))
                    .bg(rgba(theme.panel_high))
                    .border_1()
                    .border_color(rgba(self.staff_line()))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(crate::island::pet(
                                worker_id,
                                "claude",
                                22.0,
                                mood,
                                !self.motion.reduce_motion,
                            ))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_semibold()
                                    .text_color(rgba(theme.text_primary))
                                    .child(worker_id.to_owned()),
                            )
                            .when_some(project_tag, |row, tag| {
                                row.child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded(px(5.))
                                        .bg(rgba(self.staff_field()))
                                        .text_size(px(10.5))
                                        .text_color(rgba(theme.text_secondary))
                                        .child(tag.to_owned()),
                                )
                            })
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(rgba(with_alpha(badge_col, 30)))
                                    .text_size(px(11.))
                                    .font_semibold()
                                    .text_color(rgba(badge_col))
                                    .child(super::view::outcome_label(outcome)),
                            ),
                    )
                    .when(!text.trim().is_empty(), |card| {
                        card.child(
                            div()
                                .w_full()
                                .block()
                                .text_size(px(13.))
                                .line_height(relative(1.6))
                                .child(
                                    ui::component::text::TextView::markdown(
                                        gpui::SharedString::from(format!("ws-wk-res-{index}")),
                                        crate::preview::rich_link::linkify_inline_paths(text),
                                    )
                                    .style(appearance::reply_style(theme))
                                    .on_link_click(crate::app::staff::handle_link_click)
                                    .selectable(true)
                                    .h_auto(),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_workspace_staff_reply(
        &self,
        reply: &StaffReply,
        meta: ReplyRenderMeta,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.staff_theme();
        let running = reply.is_running();
        let index = meta.index;
        let group_name = gpui::SharedString::from(format!("ws-staff-reply-{index}"));
        crate::app::staff::register_link_target(window, cx);

        let mut stack = div()
            .group(group_name.clone())
            .w(px(tokens::READING_WIDTH))
            .flex_shrink_1()
            .min_w_0()
            .px(px(6.))
            .py(px(6.))
            .rounded(px(14.))
            .border_1()
            .border_color(rgba(if meta.highlighted {
                theme.accent
            } else {
                0x00000000
            }))
            .flex()
            .flex_col()
            .gap(px(tokens::SPACE_12))
            .text_size(px(tokens::BODY_TEXT))
            .line_height(relative(tokens::BODY_LEADING))
            .child(staff_byline_with_time(self, meta.time_label))
            .children(render_workspace_process(self, index, reply, cx));

        if running && reply.parts.is_empty() {
            stack = stack.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(tokens::SPACE_8))
                    .text_size(px(tokens::LABEL_TEXT))
                    .text_color(rgba(theme.text_secondary))
                    .child(if self.motion.reduce_motion {
                        Icon::new(IconName::Loader)
                            .with_size(px(14.))
                            .into_any_element()
                    } else {
                        Spinner::new()
                            .with_size(px(14.))
                            .color(rgba(theme.accent_cyan).into())
                            .into_any_element()
                    })
                    .child(t("staff.response_waiting")),
            );
        }

        let last_text = reply
            .parts
            .iter()
            .rposition(|part| matches!(part, StaffPart::Text(_)));
        let mut goal_approvals: Vec<(usize, String, String)> = Vec::new();
        for (pos, part) in reply.parts.iter().enumerate() {
            match part {
                StaffPart::Text(text) => {
                    let streaming = running && last_text == Some(pos);
                    let md = if streaming {
                        text.clone()
                    } else {
                        crate::preview::rich_link::linkify_inline_paths(text)
                    };
                    stack = stack.child(
                        div().w_full().block().flex_none().child(
                            ui::component::text::TextView::markdown(
                                gpui::SharedString::from(format!("ws-staff-md-{index}-{pos}")),
                                md,
                            )
                            .style(appearance::reply_style(theme))
                            .on_link_click(crate::app::staff::handle_link_click)
                            .selectable(true)
                            .h_auto()
                            .flex_none(),
                        ),
                    );
                }
                StaffPart::MapUpdate(summary) => {
                    stack = stack.child(self.render_map_update_capsule(summary, index, pos, cx));
                    if summary.api_cmd == "create" {
                        goal_approvals.push((pos, summary.map_id.clone(), summary.wish_id.clone()));
                    }
                }
                StaffPart::Proposal(proposal_id) => {
                    stack = stack.children(self.render_workspace_proposal_card(
                        *proposal_id,
                        index,
                        pos,
                        cx,
                    ));
                }
                _ => {}
            }
        }
        // 将建图推进决策卡放在本轮说明文案正下方，与「确认下方决策卡」阅读顺序完全一致。
        for (pos, map_id, wish_id) in goal_approvals {
            stack =
                stack.children(self.render_goal_approval_card(&map_id, &wish_id, index, pos, cx));
        }

        let note = match reply.status {
            ReplyStatus::Stopped => Some("staff.reply_stopped"),
            ReplyStatus::Failed => Some("staff.response_failed"),
            ReplyStatus::Running | ReplyStatus::Done => None,
        };
        if let Some(key) = note {
            stack = stack.child(
                div()
                    .text_size(px(tokens::LABEL_TEXT))
                    .text_color(rgba(theme.accent_warm))
                    .child(t(key)),
            );
        }
        let plain = reply.text();
        if !running && !plain.is_empty() {
            stack = stack.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .opacity(0.)
                    .group_hover(group_name, |s| s.opacity(1.))
                    .child(
                        Button::new(("ws-staff-copy", index))
                            .custom(self.staff_button_style(false, cx))
                            .small()
                            .w(px(28.))
                            .h(px(28.))
                            .rounded(px(8.))
                            .icon(
                                Icon::new(IconName::Copy)
                                    .size(px(14.))
                                    .text_color(rgba(theme.text_secondary)),
                            )
                            .tooltip(t("staff.copy"))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(plain.clone()));
                                app.show_staff_toast(
                                    ui::i18n::message("staff.copied", &[]),
                                    None,
                                    cx,
                                );
                            })),
                    ),
            );
        }

        div()
            .w_full()
            .pt(px(10.))
            .pb(px(22.))
            .flex()
            .justify_center()
            .when(meta.dimmed, |d| d.opacity(0.28))
            .child(stack)
            .into_any_element()
    }
}
