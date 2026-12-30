//! 左侧愿望清单（无外框壳底、分组目标/愿望/已完成、18px 圆形状态环、快捷新建）与只读历史归档。

use super::wish_row::section_header;
use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Focusable, Stateful, Window};
use norma::protocol::{Wish, WishStatus};
use ui::component::{
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    IconName, Sizable, StyledExt,
};
use ui::i18n::text as t;

impl MultisoulApp {
    pub(super) fn ensure_staff_wish_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.staff.ws.wish_search.is_none() {
            let search = cx.new(|cx| {
                InputState::new(window, cx).placeholder(ui::i18n::input_placeholder(
                    "staff.matter.search",
                    window,
                    cx,
                ))
            });
            cx.subscribe_in(&search, window, |app, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    app.staff.ws.wish_query = input.read(cx).value().trim().to_lowercase();
                    cx.notify();
                }
            })
            .detach();
            self.staff.ws.wish_search = Some(search);
        }
        if self.staff.ws.wish_input.is_some() {
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(ui::i18n::input_placeholder(
                    "staff.wishes.placeholder",
                    window,
                    cx,
                ))
                .validate(|value, _| !value.contains(['\n', '\r']))
        });
        cx.subscribe_in(
            &input,
            window,
            |app, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
                if matches!(event, InputEvent::PressEnter { .. }) {
                    app.submit_staff_wish_input(input, window, cx);
                }
            },
        )
        .detach();
        self.staff.ws.wish_input = Some(input);
    }

    fn submit_staff_wish_input(
        &mut self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let owner = self.staff.ws.wish_draft_owner;
        let area_id = self.staff.ws.wish_draft_area_id.clone();
        self.user_create_wish(text, owner, area_id, cx);
        self.staff.ws.wish_draft_area_id = None;
        input.update(cx, |state, cx| state.set_value("", window, cx));
    }

    pub(super) fn render_staff_wish_list(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.ensure_staff_wish_input(window, cx);
        let theme = self.staff_theme();
        let wish_input = self
            .staff
            .ws
            .wish_input
            .as_ref()
            .expect("wish input initialized")
            .clone();
        let pulse_area = self.staff.ws.project_pulse_filter.clone();
        let focused_wish_id = self.staff.ws.chat_wish().map(|w| w.id.as_str());
        let visible = self.staff.ws.filtered_wishes();
        let deleted: Vec<Wish> = self
            .staff
            .ws
            .wishes
            .iter()
            .filter(|w| {
                w.status == WishStatus::Archived
                    && pulse_area
                        .as_deref()
                        .is_none_or(|area| w.area_id.as_deref() == Some(area))
            })
            .cloned()
            .collect();

        let groups = [
            "staff.matter.attention",
            "staff.matter.working",
            "staff.matter.waiting",
        ];
        let completed: Vec<_> = visible
            .iter()
            .filter(|w| w.status == WishStatus::Done)
            .cloned()
            .collect();

        let input_for_btn = wish_input.clone();
        let can_add = !wish_input.read(cx).value().trim().is_empty();
        let brand = div()
            .id("staff-brand")
            .pl(px(10.))
            .h(px(72.))
            .flex_none()
            .flex()
            .items_center()
            .pt(px(14.))
            .gap(px(8.))
            .window_control_area(gpui::WindowControlArea::Drag)
            .child(
                Button::new("staff-directory")
                    .custom(self.staff_link_style(cx))
                    .p(px(0.))
                    .child(gpui::img(crate::assets::APP_LOGO_ASSET).size(px(32.)))
                    .tooltip(t("chrome.all_workspaces"))
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.navigate_desktop_shortcut(
                            crate::shortcuts::ShortcutCommandId::ShowWorkspaceDirectory,
                            window,
                            cx,
                        )
                    })),
            )
            .child(div().text_size(px(18.)).font_semibold().child("Norma OS"))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.))
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.matter.brand")),
            )
            .child(
                Button::new("staff-appearance")
                    .custom(self.staff_link_style(cx))
                    .child(
                        div()
                            .text_size(px(21.))
                            .text_color(rgba(theme.text_secondary))
                            .child("☼"),
                    )
                    .on_click(cx.listener(|app, event, window, cx| {
                        app.on_toolbar_settings(event, window, cx);
                        app.select_settings_section(
                            crate::settings::panel::SettingsSection::Themes,
                            window,
                            cx,
                        );
                    })),
            );
        let overlay = super::sidebar_width(window) == 0.;
        let header = div()
            .flex_none()
            .px(px(6.))
            .pt(px(4.))
            .pb(px(8.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .when(overlay, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(self.legacy_archive_button(window, cx))
                        .child(self.wish_filter_chips(cx)),
                )
            })
            .child(
                div()
                    .id("staff-wish-input")
                    .debug_selector(|| "staff-wish-input".into())
                    .h(px(36.))
                    .pl(px(0.))
                    .pr(px(5.))
                    .rounded(px(6.))
                    .when(wish_input.focus_handle(cx).is_focused(window), |el| {
                        el.bg(rgba(theme.panel_high))
                    })
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(
                        Button::new("staff-wish-add-btn")
                            .custom(self.staff_button_style(can_add, cx))
                            .xsmall()
                            .w(px(16.))
                            .h(px(24.))
                            .p(px(0.))
                            .rounded(px(6.))
                            .icon(IconName::Plus)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                if input_for_btn.read(cx).value().trim().is_empty() {
                                    input_for_btn.focus_handle(cx).focus(window, cx);
                                } else {
                                    app.submit_staff_wish_input(&input_for_btn, window, cx);
                                }
                            })),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&wish_input)
                                .appearance(false)
                                .text_size(px(14.))
                                .cleanable(true),
                        ),
                    ),
            )
            .when_some(self.staff.ws.wish_search.as_ref(), |head, search| {
                head.child(
                    div()
                        .h(px(34.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(ui::component::Icon::new(IconName::Search).with_size(px(15.)))
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(search)
                                    .appearance(false)
                                    .text_size(px(14.))
                                    .cleanable(true),
                            ),
                        )
                        .child(
                            Button::new("staff-owner-filter")
                                .custom(self.staff_button_style(
                                    self.staff.ws.filter_open
                                        || self.staff.ws.wish_filter
                                            != super::workspace_state::WishFilter::All,
                                    cx,
                                ))
                                .xsmall()
                                .icon(IconName::Menu)
                                .tooltip(t("staff.wishes.title"))
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.staff.ws.filter_open = !app.staff.ws.filter_open;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when(
                !overlay
                    && (self.staff.ws.filter_open
                        || self.staff.ws.wish_filter != super::workspace_state::WishFilter::All),
                |el| el.child(self.wish_filter_chips(cx)),
            )
            .child(self.staff_catalog(cx))
            .child(self.status_filter_chips(cx))
            .when(can_add, |head| head.child(self.wish_draft_controls(cx)))
            .when_some(pulse_area.as_deref(), |head, area| {
                head.child(self.wish_project_filter(area, cx))
            })
            .children(self.render_wish_error_banner(cx));

        let mut list = div()
            .id("staff-wish-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(2.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(2.));

        if visible.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(18.))
                    .text_size(px(12.))
                    .text_color(rgba(theme.text_tertiary))
                    .child(t(
                        if self.staff.ws.wish_query.is_empty()
                            && !self
                                .staff
                                .ws
                                .wishes
                                .iter()
                                .any(|w| w.status != WishStatus::Archived)
                        {
                            "staff.wishes.empty"
                        } else {
                            "staff.matter.no_match"
                        },
                    )),
            );
        } else {
            for (i, key) in groups.into_iter().enumerate() {
                let rows: Vec<_> = visible
                    .iter()
                    .filter(|w| w.status != WishStatus::Done && self.staff.ws.matter_group(w) == i)
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                list = list.child(section_header(
                    t(key),
                    rows.len(),
                    i == 0,
                    theme.text_tertiary,
                ));
                for wish in rows {
                    list = list.child(self.render_wish_row(
                        wish,
                        focused_wish_id == Some(wish.id.as_str()),
                        cx,
                    ));
                }
            }
            if !completed.is_empty() {
                let open = self.staff.ws.wish_completed_open;
                list = list.child(
                    Button::new("staff-wish-done-toggle")
                        .custom(self.staff_button_style(false, cx))
                        .xsmall()
                        .h(px(24.))
                        .px(px(6.))
                        .justify_start()
                        .label(format!(
                            "{} {} ({})",
                            if open { "▾" } else { "▸" },
                            t("staff.wishes.section_done"),
                            completed.len()
                        ))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.staff.ws.wish_completed_open = !app.staff.ws.wish_completed_open;
                            cx.notify();
                        })),
                );
                if open {
                    for wish in &completed {
                        let focused = focused_wish_id == Some(wish.id.as_str());
                        list = list.child(self.render_wish_row(wish, focused, cx));
                    }
                }
            }
        }
        if !deleted.is_empty() {
            let deleted_open = self.staff.ws.wish_deleted_open;
            list = list.child(
                Button::new("staff-wish-deleted-toggle")
                    .debug_selector(|| "staff-wish-deleted-toggle".into())
                    .custom(self.staff_button_style(false, cx))
                    .xsmall()
                    .h(px(24.))
                    .px(px(6.))
                    .justify_start()
                    .label(format!(
                        "{} {} ({})",
                        if deleted_open { "▾" } else { "▸" },
                        t("staff.wishes.section_deleted"),
                        deleted.len()
                    ))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.staff.ws.wish_deleted_open = !app.staff.ws.wish_deleted_open;
                        cx.notify();
                    })),
            );
            if deleted_open {
                for wish in &deleted {
                    list = list.child(self.render_deleted_wish_row(wish, cx));
                }
            }
        }

        div()
            .id("staff-wish-list")
            .debug_selector(|| "staff-wish-list".into())
            .w(px(264.))
            .px(px(10.))
            .border_r_1()
            .border_color(rgba(0xffffff19))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .child(brand)
            .child(header)
            .child(list)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_start()
                    .px(px(8.))
                    .border_t_1()
                    .border_color(rgba(self.staff_line()))
                    .py(px(8.))
                    .gap(px(6.))
                    .when(!overlay, |el| {
                        el.child(self.legacy_archive_button(window, cx))
                    })
                    .when(
                        !self.staff.ws.wishes.is_empty() || self.staff.ws.has_workspace_history(),
                        |col| {
                            col.child(
                                Button::new("workspace-history")
                                    .custom(self.staff_button_style(false, cx))
                                    .small()
                                    .icon(IconName::Menu)
                                    .label(t(if self.staff.ws.has_workspace_history() {
                                        "staff.matter.workspace_history"
                                    } else {
                                        "staff.right.tab_radar"
                                    }))
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.staff.ws.attached_wish_id = None;
                                        app.staff.ws.show_radar();
                                        if f32::from(window.viewport_size().width) < 1180. {
                                            app.staff.sidebar_open = false;
                                        }
                                        cx.notify();
                                    })),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .border_t_1()
                    .border_color(rgba(self.staff_line()))
                    .px(px(8.))
                    .pb(px(12.))
                    .flex()
                    .items_start()
                    .text_size(px(11.))
                    .text_color(rgba(theme.text_tertiary))
                    .child(
                        Button::new("staff-footer-canvas")
                            .small()
                            .custom(self.staff_button_style(false, cx))
                            .icon(IconName::ArrowLeft)
                            .label(t("staff.back_to_canvas"))
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.set_staff_mode(false, window, cx)
                            })),
                    ),
            )
    }
}
