//! 左侧愿望清单（无外框壳底、分组目标/愿望/已完成、18px 圆形状态环、悬停「交给 Norma」）与只读历史归档。

use super::wish_row::section_header;
use super::workspace_state::WishFilter;
use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Focusable, Stateful, Window};
use norma::protocol::{Wish, WishOwner, WishStatus};
use ui::component::{
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    IconName, Sizable, StyledExt,
};
use ui::i18n::text as t;

impl MultisoulApp {
    pub(super) fn ensure_staff_wish_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let filter = self.staff.ws.wish_filter;
        let pulse_area = self.staff.ws.project_pulse_filter.clone();
        let focused_wish_id = self.staff.ws.focused_wish().map(|w| w.id.clone());
        let visible: Vec<Wish> = self
            .staff
            .ws
            .wishes
            .iter()
            .filter(|w| {
                w.status != WishStatus::Archived
                    && pulse_area
                        .as_deref()
                        .is_none_or(|area| w.area_id.as_deref() == Some(area))
                    && match filter {
                        WishFilter::All => true,
                        WishFilter::Me => w.owner == WishOwner::Me,
                        WishFilter::Agent => w.owner == WishOwner::Agent,
                        WishFilter::Done => w.status == WishStatus::Done,
                    }
            })
            .cloned()
            .collect();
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

        let mapped_open: Vec<Wish> = visible
            .iter()
            .filter(|w| w.status != WishStatus::Done && w.map_id.is_some())
            .cloned()
            .collect();
        let unmapped_open: Vec<Wish> = visible
            .iter()
            .filter(|w| w.status != WishStatus::Done && w.map_id.is_none())
            .cloned()
            .collect();
        let completed: Vec<Wish> = visible
            .iter()
            .filter(|w| w.status == WishStatus::Done)
            .cloned()
            .collect();

        let input_for_btn = wish_input.clone();
        let can_add = !wish_input.read(cx).value().trim().is_empty();
        let header = div()
            .flex_none()
            .px(px(6.))
            .pt(px(4.))
            .pb(px(8.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_semibold()
                                    .text_color(rgba(theme.text_primary))
                                    .child(t("staff.wishes.title")),
                            )
                            .child(self.legacy_archive_button(window, cx)),
                    )
                    .child(self.wish_draft_controls(cx)),
            )
            .child(
                div()
                    .id("staff-wish-input")
                    .debug_selector(|| "staff-wish-input".into())
                    .h(px(36.))
                    .pl(px(10.))
                    .pr(px(5.))
                    .rounded(px(10.))
                    .bg(rgba(theme.panel))
                    .border_1()
                    .border_color(rgba(if wish_input.focus_handle(cx).is_focused(window) {
                        theme.accent
                    } else {
                        self.staff_line()
                    }))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&wish_input)
                                .appearance(false)
                                .text_size(px(12.5))
                                .cleanable(true),
                        ),
                    )
                    .child(
                        Button::new("staff-wish-add-btn")
                            .custom(self.staff_button_style(can_add, cx))
                            .xsmall()
                            .w(px(24.))
                            .h(px(24.))
                            .p(px(0.))
                            .rounded(px(6.))
                            .icon(IconName::Plus)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.submit_staff_wish_input(&input_for_btn, window, cx);
                            })),
                    ),
            )
            .child(self.wish_filter_chips(cx))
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
            .gap(px(4.));

        if mapped_open.is_empty() && unmapped_open.is_empty() && completed.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(18.))
                    .text_size(px(12.))
                    .text_color(rgba(theme.text_tertiary))
                    .child(t("staff.wishes.empty")),
            );
        } else {
            if !mapped_open.is_empty() {
                list = list.child(section_header(
                    t("staff.wishes.section_mapped"),
                    mapped_open.len(),
                    theme.accent,
                    theme.text_tertiary,
                ));
                for wish in &mapped_open {
                    let focused = focused_wish_id.as_deref() == Some(wish.id.as_str());
                    list = list.child(self.render_wish_row(wish, focused, cx));
                }
            }
            if !unmapped_open.is_empty() {
                list = list.child(section_header(
                    t("staff.wishes.section_open"),
                    unmapped_open.len(),
                    theme.text_secondary,
                    theme.text_tertiary,
                ));
                for wish in &unmapped_open {
                    let focused = focused_wish_id.as_deref() == Some(wish.id.as_str());
                    list = list.child(self.render_wish_row(wish, focused, cx));
                }
            }
            if !completed.is_empty() {
                let open = self.staff.ws.wish_completed_open || filter == WishFilter::Done;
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
                        let focused = focused_wish_id.as_deref() == Some(wish.id.as_str());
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
            .w(px(270.))
            .flex_none()
            .h_full()
            .bg(rgba(theme.graphite))
            .flex()
            .flex_col()
            .child(header)
            .child(list)
    }
}
