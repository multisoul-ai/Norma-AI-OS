use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Stateful, Window};
use norma::protocol::{TaskDisplayStatus, WorkerOutcome};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::text as t;

impl MultisoulApp {
    pub(crate) fn render_staff_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.desktop_workspace.active_id.is_none() {
            return self.render_legacy_project_staff_workspace(window, cx);
        }
        self.ensure_workspace_staff_loaded(cx);
        self.ensure_staff_inputs(window, cx);
        let theme = self.staff_theme();
        let viewport_w = f32::from(window.viewport_size().width);
        let show_left = super::sidebar_width(window) > 0. && !self.staff.fullscreen;
        let show_overlay_left = super::sidebar_width(window) == 0. && self.staff.sidebar_open;
        let sidebar_visible = show_left || show_overlay_left;
        if !show_left && !self.staff.sidebar_open {
            self.staff.ws.legacy_archive_trigger = None;
        }
        let in_content_drawer =
            self.staff.ws.right_mode == workspace_state::StaffRightPaneMode::ContentDrawer;
        let show_wide_right =
            viewport_w >= 1180.0 && !in_content_drawer && self.staff.ws.right_pane_open;
        let show_narrow_right =
            viewport_w < 1180.0 && !in_content_drawer && self.staff.ws.narrow_drawer_open;
        let content_drawer_space = if in_content_drawer {
            self.desktop_assistant_layout(window).right_space
        } else {
            0.0
        };
        let right_w = if show_wide_right {
            let reserved = if show_left { 270.0 + 48.0 } else { 36.0 };
            (viewport_w - reserved - 360.0).clamp(356.0, 436.0)
        } else {
            0.0
        };

        // 中栏扣除两侧面板、各自的间隙与外层水平内边距。
        let chat_width = (viewport_w
            - 24.
            - content_drawer_space
            - if show_left { 270. + 12. } else { 0. }
            - if show_wide_right { right_w + 12. } else { 0. })
        .max(320.);

        div()
            .id("staff-workspace")
            .debug_selector(|| "staff-workspace".into())
            .absolute()
            .top(px(self.staff_panel_top()))
            .bottom_0()
            .left_0()
            .right_0()
            .border_t_1()
            .border_color(rgba(self.staff_line()))
            .bg(rgba(if self.staff.ws.chat_wish().is_some() {
                ui::icons::with_alpha(theme.graphite, 246)
            } else {
                appearance::workspace_scrim(theme)
            }))
            .text_color(rgba(theme.text_primary))
            .text_size(px(14.))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("staff-task-body")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .mr(px(content_drawer_space))
                    .px(px(12.))
                    .pt(px(8.))
                    .pb(px(12.))
                    .gap(px(12.))
                    .when(show_left, |body| {
                        body.child(self.render_staff_wish_list(window, cx))
                    })
                    .child(self.render_workspace_staff_chat(chat_width, window, cx))
                    .when(show_wide_right, |body| {
                        body.child(self.render_staff_right_pane(right_w, window, cx))
                    }),
            )
            .when(show_overlay_left, |panel| {
                panel.child(
                    div()
                        .absolute()
                        .top(px(48.))
                        .bottom(px(12.))
                        .left(px(8.))
                        .occlude()
                        .bg(rgba(theme.graphite))
                        .child(self.render_staff_wish_list(window, cx)),
                )
            })
            .when(show_narrow_right, |panel| {
                panel.child(self.render_narrow_staff_right_drawer(window, cx))
            })
            .when(
                !sidebar_visible && self.staff.ws.wish_error.is_some(),
                |panel| {
                    panel.child(
                        div()
                            .absolute()
                            .top(px(10.))
                            .left_0()
                            .right_0()
                            .px(px(12.))
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(420.))
                                    .occlude()
                                    .children(self.render_wish_error_banner(cx)),
                            ),
                    )
                },
            )
            .children(self.render_present_toast(cx))
            .child(self.staff_archive_toast(cx))
            .children(self.render_knowledge_map_expanded(window, cx))
            .children(self.render_wish_complete_modal(cx))
            .children(self.render_wish_delete_modal(window, cx))
            .children(self.render_clear_conversation_modal(window, cx))
            .children(self.render_node_dispatch_modal(cx))
            .child(self.staff_worker_remove_confirm(cx))
    }

    fn render_legacy_project_staff_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let layout = self.desktop_assistant_layout(window);
        self.sync_staff_workspace(window, cx);
        self.ensure_staff_inputs(window, cx);
        let theme = self.staff_theme();
        div()
            .id("staff-workspace")
            .debug_selector(|| "staff-workspace".into())
            .absolute()
            .top(px(self.staff_panel_top()))
            .bottom_0()
            .left_0()
            .right_0()
            .border_t_1()
            .border_color(rgba(self.staff_line()))
            .bg(rgba(appearance::workspace_scrim(theme)))
            .text_color(rgba(theme.text_primary))
            .text_size(px(14.))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("staff-task-body")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .mr(px(layout.right_space))
                    .p(px(12.))
                    .gap(px(12.))
                    .when(
                        super::sidebar_width(window) > 0. && !self.staff.fullscreen,
                        |body| body.child(self.staff_task_list("", window, cx)),
                    )
                    .child(self.staff_conversation_area(window, cx)),
            )
            .child(self.staff_archive_toast(cx))
            .child(self.staff_worker_remove_confirm(cx))
    }

    pub(super) fn render_staff_conversation(
        &mut self,
        project_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.sync_staff_images_slot();
        self.load_staff_tasks(cx);
        self.ensure_staff_inputs(window, cx);
        let selected = self
            .staff
            .selected
            .as_ref()
            .and_then(|id| self.staff.tasks.get(id))
            .cloned();
        let mut center = div().flex_1().min_w_0().h_full().flex().flex_col();
        if let Some(task) = &selected {
            self.ensure_staff_question_editors(task, window, cx);
            // Header and worker strip share the 760px reading column with messages and composer.
            let mut head = div().w_full().max_w(px(800.)).child(self.staff_task_header(
                task,
                project_name,
                cx,
            ));
            if !task.workers.is_empty() {
                head = head.child(self.staff_workers(task, cx));
            }
            center = center.child(
                div()
                    .debug_selector(|| "staff-conversation-header".into())
                    .flex_none()
                    .flex()
                    .justify_center()
                    .border_b_1()
                    .border_color(rgba(self.staff_line()))
                    .child(head),
            );
            if task.archived {
                center = center.child(self.staff_archived_banner());
            }
            // max_offset 要到本帧布局才更新。贴底时 near_bottom 仍是上一帧的真，
            // 但这一帧内容可能已经更高；标记必须在本帧打上，否则没有下一帧时最后几行停在视口下面。
            if self.staff.pinned {
                self.staff.scroll.scroll_to_bottom();
                if !self.staff_near_bottom() {
                    cx.notify();
                }
            }
            let messages = self.staff_message_list(task, window, cx);
            let theme = self.staff_theme();
            // 用户上翻后不抢滚动；离开底部时给出「回到最新」，点一下回到底部并恢复跟随。
            let latest = (!self.staff_near_bottom()).then(|| {
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(12.))
                    .flex()
                    .justify_center()
                    .child(
                        Button::new("staff-scroll-latest")
                            .debug_selector(|| "staff-scroll-latest".into())
                            .custom(self.staff_button_style(false, cx))
                            .small()
                            .h(px(32.))
                            .px(px(16.))
                            .rounded_full()
                            .bg(rgba(theme.panel_high))
                            .label(t("staff.scroll_latest"))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.pinned = true;
                                app.staff.scroll.scroll_to_bottom();
                                app.notify_staff(cx);
                            })),
                    )
            });
            center = center.child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(messages)
                    .children(latest),
            );
        } else {
            center = center.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .gap(px(14.))
                    .p(px(28.))
                    .child(crate::app::chrome::brand_logo())
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_semibold()
                            .child(t("staff.start_title")),
                    )
                    .child(
                        div()
                            .max_w(px(460.))
                            .text_size(px(14.))
                            .text_center()
                            .text_color(rgba(self.staff_theme().text_secondary))
                            .child(t("staff.start_hint")),
                    ),
            );
        }
        if let Some(error) = &self.staff.error {
            let destructive = self.staff_theme().destructive;
            // Material error container: tonal fill, message left, retry pill right, aligned with the composer column.
            center = center.child(
                div().flex().justify_center().px(px(24.)).pb(px(12.)).child(
                    div()
                        .w_full()
                        .max_w(px(800.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(16.))
                        .py(px(10.))
                        .rounded(px(16.))
                        .bg(rgba(ui::icons::with_alpha(destructive, 24)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.))
                                .text_color(rgba(destructive))
                                .child(error.clone()),
                        )
                        .child(
                            Button::new("staff-retry")
                                .ghost()
                                .small()
                                .h(px(32.))
                                .rounded(px(16.))
                                .px(px(14.))
                                .label(t("staff.retry"))
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.staff.error = None;
                                    app.staff.loaded = false;
                                    app.load_staff_tasks(cx);
                                    app.notify_staff(cx);
                                })),
                        ),
                ),
            );
        }
        center = center.child(self.staff_composer(window, cx));
        center
    }

    pub(super) fn staff_message_list(
        &self,
        task: &Task,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut messages = div()
            .id("staff-messages")
            .track_scroll(&self.staff.scroll)
            // 滚动位置不触发重绘；通知一次，「回到最新」才能随位置出现或消失。
            .on_scroll(cx.listener(|app, event: &gpui::ScrollEvent, _, cx| {
                // 监听在 GPUI 改偏移之前，用这一笔之后的位置判断。
                app.staff_note_scroll_wheel(event.delta.pixel_delta(px(20.)).y);
                app.notify_staff(cx)
            }))
            .debug_selector(|| "staff-messages".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(20.))
            .py(px(16.))
            .flex()
            .flex_col()
            .gap(px(messages::tokens::SPACE_24));
        for index in messages::rows::rows(task) {
            messages =
                messages.child(self.render_message(task, index, &task.messages[index], window, cx));
        }
        // 已入队但还没开始的轮次：回复行还不存在，先给出等待反馈。
        let activity = self.staff.activity.get(&task.id);
        let session_wait = activity.is_some_and(|item| item.session_wait);
        let waiting = activity.is_some_and(|item| item.queued > 0);
        let running = task.has_running_reply();
        if (session_wait || waiting) && !running {
            let queued_text = if session_wait {
                t("staff.worker_queued")
            } else {
                t("staff.response_queued")
            };
            messages = messages.child(messages::message_row(
                messages::message_column().child(
                    div()
                        .id("staff-response-queued")
                        .debug_selector(|| "staff-response-queued".into())
                        .text_size(px(12.))
                        .text_color(rgba(self.staff_theme().text_secondary))
                        .child(queued_text),
                ),
            ));
        }
        messages
    }

    pub(super) fn staff_line(&self) -> u32 {
        ui::icons::with_alpha(self.staff_theme().text_primary, 22)
    }
}

pub(super) fn status_label(status: TaskDisplayStatus) -> &'static str {
    t(match status {
        TaskDisplayStatus::NeedsYou => "staff.needs_you",
        TaskDisplayStatus::Running => "staff.running",
        TaskDisplayStatus::Waiting => "staff.waiting",
        TaskDisplayStatus::Merging => "staff.merging",
        TaskDisplayStatus::Done => "staff.done",
    })
}
pub(super) fn outcome_label(outcome: WorkerOutcome) -> &'static str {
    t(match outcome {
        WorkerOutcome::Succeeded => "staff.result_received",
        WorkerOutcome::Failed => "staff.failed",
        WorkerOutcome::Interrupted => "staff.interrupted",
        WorkerOutcome::Unavailable => "staff.result_unavailable",
    })
}
