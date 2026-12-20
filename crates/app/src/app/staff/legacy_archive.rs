//! 左侧底部折叠区：旧版按项目 `tasks.json` 只读历史会话归档（不改写磁盘，仅列现存项目）。

use super::*;
use gpui::{div, prelude::*, px, rgba, Div};
use ui::component::{
    button::{Button, ButtonVariants},
    IconName, Sizable,
};
use ui::i18n::text as t;
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_legacy_archive_section(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.staff_theme();
        let expanded = self.staff.ws.legacy_expanded;
        let selected_id = self.staff.ws.selected_legacy_task_id.clone();
        let mut box_el = div()
            .flex_none()
            .border_t_1()
            .border_color(rgba(self.staff_line()))
            .px(px(8.))
            .py(px(6.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                Button::new("staff-legacy-archive-toggle")
                    .debug_selector(|| "staff-legacy-archive-toggle".into())
                    .custom(self.staff_button_style(expanded, cx))
                    .small()
                    .w_full()
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .icon(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .label(t("staff.wishes.legacy_archive"))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.staff.ws.legacy_expanded = !app.staff.ws.legacy_expanded;
                        if app.staff.ws.legacy_expanded {
                            app.ensure_workspace_legacy_archive_loaded(cx);
                        }
                        cx.notify();
                    })),
            );
        if !expanded {
            return box_el;
        }
        box_el = box_el.child(
            div()
                .px(px(6.))
                .text_size(px(10.5))
                .text_color(rgba(theme.text_tertiary))
                .child(t("staff.wishes.legacy_readonly")),
        );
        if self.staff.ws.legacy_archive.is_empty() {
            return box_el.child(
                div()
                    .px(px(6.))
                    .py(px(6.))
                    .text_size(px(11.5))
                    .text_color(rgba(theme.text_tertiary))
                    .child(t("staff.wishes.legacy_empty")),
            );
        }
        let mut list = div()
            .id("staff-legacy-archive-list")
            .max_h(px(180.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(3.));
        for item in &self.staff.ws.legacy_archive {
            let id = item.id.clone();
            let is_open = selected_id.as_deref() == Some(id.as_str());
            let row_btn = format!("staff-legacy-task-{id}");
            list = list.child(
                div()
                    .flex_none()
                    .rounded(px(8.))
                    .bg(rgba(with_alpha(
                        theme.text_primary,
                        if is_open { 16 } else { 8 },
                    )))
                    .px(px(8.))
                    .py(px(5.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        Button::new(gpui::SharedString::from(row_btn))
                            .custom(self.staff_button_style(is_open, cx))
                            .xsmall()
                            .w_full()
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.))
                                    .child(div().flex_1().truncate().child(item.title.clone()))
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(rgba(theme.text_tertiary))
                                            .child(item.project_name.clone()),
                                    ),
                            )
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if app.staff.ws.selected_legacy_task_id.as_deref()
                                    == Some(id.as_str())
                                {
                                    app.staff.ws.selected_legacy_task_id = None;
                                } else {
                                    app.staff.ws.selected_legacy_task_id = Some(id.clone());
                                }
                                cx.notify();
                            })),
                    )
                    .when(is_open, |card| {
                        let preview = item
                            .messages
                            .iter()
                            .take(4)
                            .filter(|m| !m.text.trim().is_empty())
                            .map(|m| format!("{}: {}", m.role, m.text))
                            .collect::<Vec<_>>()
                            .join("\n\n");
                        card.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgba(theme.text_secondary))
                                .child(preview),
                        )
                    }),
            );
        }
        box_el.child(list)
    }
}
