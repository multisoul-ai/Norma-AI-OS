//! 清单标题旁的旧版会话归档。只展示当前工作空间的只读快照。
use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    popover::Popover,
    Icon, IconName, Sizable, StyledExt,
};
use ui::i18n::text as t;

impl MultisoulApp {
    pub(super) fn close_legacy_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(trigger) = self.staff.ws.legacy_archive_trigger.take() {
            trigger.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn legacy_archive_button(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Popover {
        let theme = self.staff_theme();
        let trigger = window
            .use_keyed_state("staff-history-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let open = self.staff.ws.legacy_archive_trigger.is_some();
        let viewport = window.viewport_size();
        let popover = Popover::new("staff-legacy-archive")
            .open(open)
            .trigger(
                Button::new("staff-legacy-archive-toggle")
                    .debug_selector(|| "staff-legacy-archive-toggle".into())
                    .track_focus(&trigger)
                    .aria_expanded(open)
                    .custom(self.staff_button_style(open, cx))
                    .small()
                    .when(super::sidebar_width(window) > 0., |b| {
                        b.label(t("staff.wishes.legacy_archive"))
                    })
                    .rounded(px(6.))
                    .icon(Icon::empty().path("icons/archive.svg"))
                    .tooltip(t("staff.wishes.legacy_archive")),
            )
            .on_open_change(cx.listener(move |app, open: &bool, window, cx| {
                if *open {
                    app.staff.ws.legacy_archive_trigger = Some(trigger.clone());
                    app.ensure_workspace_legacy_archive_loaded(cx);
                    cx.notify();
                } else {
                    app.close_legacy_archive(window, cx);
                }
            }))
            .appearance(false)
            .w(px(440.).min(viewport.width - px(32.)))
            .rounded(px(14.))
            .border_1()
            .border_color(rgba(self.staff_line_strong()))
            .shadow_lg()
            .bg(rgba(theme.panel))
            .p(px(12.))
            .gap(px(8.));
        if !open {
            return popover;
        }

        popover
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(14.))
                            .font_semibold()
                            .text_color(rgba(theme.text_primary))
                            .child(t("staff.wishes.legacy_archive")),
                    )
                    .child(
                        Button::new("staff-legacy-archive-close")
                            .debug_selector(|| "staff-legacy-archive-close".into())
                            .custom(self.staff_button_style(false, cx))
                            .small()
                            .size(px(24.))
                            .icon(IconName::Close)
                            .tooltip(t("staff.wishes.legacy_back"))
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.close_legacy_archive(window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.wishes.legacy_readonly")),
            )
            .child(self.legacy_archive_list(window, cx))
    }

    fn legacy_archive_list(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let theme = self.staff_theme();
        if self.staff.ws.legacy_archive.is_empty() {
            return div()
                .py(px(24.))
                .text_center()
                .text_size(px(13.))
                .text_color(rgba(theme.text_secondary))
                .child(t("staff.wishes.legacy_empty"));
        }

        let mut list = div()
            .id("staff-legacy-archive-list")
            .max_h(px(400.).min(window.viewport_size().height * 0.55))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.));
        for (index, item) in self.staff.ws.legacy_archive.iter().enumerate() {
            let expanded = self.staff.ws.selected_legacy_task == Some(index);
            let heading = Button::new(("staff-legacy-task", index))
                .debug_selector(move || format!("staff-legacy-task-{index}"))
                .accessibility_label(format!("{} · {}", item.title, item.project_name))
                .aria_expanded(expanded)
                .custom(self.staff_button_style(expanded, cx))
                .small()
                .w_full()
                .h_auto()
                .p(px(8.))
                .rounded(px(8.))
                .icon(if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .whitespace_normal()
                        .line_height(px(18.))
                        .text_size(px(13.))
                        .child(div().child(item.title.clone()))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgba(theme.text_secondary))
                                .child(item.project_name.clone()),
                        ),
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.staff.ws.selected_legacy_task = (!expanded).then_some(index);
                    cx.notify();
                }));
            let row = div().flex_none().w_full().child(heading);
            list = list.child(row.when(expanded, |row| {
                let preview = item
                    .messages
                    .iter()
                    .take(4)
                    .filter(|m| !m.text.trim().is_empty())
                    .map(|m| format!("{}: {}", m.role, m.text))
                    .collect::<Vec<_>>()
                    .join("\n\n");
                row.child(
                    div()
                        .debug_selector(|| "staff-legacy-preview".into())
                        .px(px(10.))
                        .py(px(8.))
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .text_color(rgba(theme.text_secondary))
                        .child(preview),
                )
            }));
        }
        div().child(list)
    }
}
