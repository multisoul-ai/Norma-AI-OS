//! 中栏工作空间单会话消息项渲染（用户气泡、Norma 头像流式回复、地图更新胶囊与 Worker 卡片）。

use super::messages::{
    render_workspace_process, render_workspace_user_bubble, staff_byline_with_time, tokens,
};
use super::workspace_state::{StaffRightPaneMode, StaffRightTab};
use super::*;
use crate::app::brain_host::workspace_stream::format_hhmm;
use brain::session_store::segments::SessionMessageRecord;
use gpui::{div, prelude::*, px, relative, rgba, AnyElement, ClipboardItem, Div, Stateful, Window};
use norma::protocol::{ReplyStatus, StaffPart, StaffReply, TaskMessage, WorkerOutcome};
use runtime::island::bloub::Mood;
use ui::component::{
    button::{Button, ButtonVariants},
    spinner::Spinner,
    Icon, IconName, Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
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
                            .on_link_click(crate::app::staff::handle_link_click)
                            .selectable(true)
                            .h_auto()
                            .flex_none(),
                        ),
                    );
                }
                StaffPart::MapUpdate(summary) => {
                    stack = stack.child(self.render_map_update_capsule(summary, index, pos, cx));
                }
                _ => {}
            }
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
            .py(px(10.))
            .flex()
            .justify_center()
            .when(meta.dimmed, |d| d.opacity(0.28))
            .child(stack)
            .into_any_element()
    }

    fn render_map_update_capsule(
        &self,
        summary: &norma::protocol::MapUpdateSummary,
        index: usize,
        pos: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let wish_id = summary.wish_id.clone();
        let map_id = summary.map_id.clone();
        let changed = summary.node_ids.clone();
        let cap_id = format!("staff-map-update-capsule-{index}-{pos}");
        let cap_sel = cap_id.clone();
        let cap_key = match summary.api_cmd.as_str() {
            "create" => "staff.chat.map_capsule_create",
            "expand-fog" => "staff.chat.map_capsule_expand_fog",
            "set-node-status" => "staff.chat.map_capsule_status",
            _ => "staff.chat.map_capsule_patch",
        };
        let cmd_tag = format!("map {}", summary.api_cmd);
        let capsule_text = tf(cap_key, &[("rev", summary.rev.to_string())]);
        div()
            .id(gpui::SharedString::from(cap_id))
            .debug_selector(move || cap_sel.clone())
            .px(px(12.))
            .py(px(8.))
            .rounded(px(12.))
            .bg(rgba(theme.panel_high))
            .border_1()
            .border_color(rgba(self.staff_selected_line()))
            .hover(move |s| s.border_color(rgba(theme.accent)))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .on_click(cx.listener(move |app, _, window, cx| {
                app.staff.ws.focused_wish_id = Some(wish_id.clone());
                app.staff.ws.focused_map_id = Some(map_id.clone());
                if let Some(first) = changed.first() {
                    app.staff.ws.selected_node_id = Some(first.clone());
                }
                app.staff.ws.mark_nodes_highlighted(&map_id, &changed);
                app.switch_staff_right_mode(StaffRightPaneMode::Staff, cx);
                app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                if f32::from(window.viewport_size().width) < 1180.0 {
                    app.staff.ws.narrow_drawer_open = true;
                } else {
                    app.staff.ws.right_pane_open = true;
                }
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(div().size(px(7.)).rounded_full().bg(rgba(theme.accent)))
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(1.5))
                            .rounded(px(5.))
                            .bg(rgba(self.staff_field()))
                            .text_size(px(10.5))
                            .font_medium()
                            .text_color(rgba(theme.accent))
                            .child(cmd_tag),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_medium()
                            .text_color(rgba(theme.text_primary))
                            .child(capsule_text),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.5))
                    .font_medium()
                    .text_color(rgba(theme.accent))
                    .child(format!("{} →", t("staff.chat.view_on_map"))),
            )
    }
}
