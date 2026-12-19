//! 左侧愿望清单（我 / Agent 归属、多项目标签、剩 N 项徽标、交给 Norma）与只读历史会话归档。

use super::workspace_state::{StaffRightPaneMode, StaffRightTab, WishFilter};
use super::*;
use brain::knowledge_map::compute_metrics;
use gpui::{div, prelude::*, px, rgba, Div, Focusable, Stateful, Window};
use norma::protocol::{NodeStatus, NodeWorkerState, Wish, WishOwner, WishStatus};
use ui::component::{
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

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
                    let text = input.read(cx).value().trim().to_owned();
                    if !text.is_empty() {
                        let owner = app.staff.ws.wish_draft_owner;
                        let area_id = app.staff.ws.wish_draft_area_id.clone();
                        app.user_create_wish(text, owner, area_id, cx);
                        input.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                }
            },
        )
        .detach();
        self.staff.ws.wish_input = Some(input);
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
        let wishes: Vec<Wish> = self
            .staff
            .ws
            .wishes
            .iter()
            .filter(|w| {
                pulse_area
                    .as_deref()
                    .is_none_or(|area| w.area_id.as_deref() == Some(area))
                    && match filter {
                        WishFilter::All => w.status != WishStatus::Done,
                        WishFilter::Me => w.owner == WishOwner::Me && w.status != WishStatus::Done,
                        WishFilter::Agent => {
                            w.owner == WishOwner::Agent && w.status != WishStatus::Done
                        }
                        WishFilter::Done => w.status == WishStatus::Done,
                    }
            })
            .cloned()
            .collect();

        let header = div()
            .flex_none()
            .px(px(10.))
            .pt(px(10.))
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
                            .text_size(px(14.))
                            .font_semibold()
                            .child(t("staff.wishes.title")),
                    )
                    .child(self.wish_draft_controls(cx)),
            )
            .child(
                div()
                    .id("staff-wish-input")
                    .debug_selector(|| "staff-wish-input".into())
                    .h(px(36.))
                    .px(px(10.))
                    .rounded(px(10.))
                    .bg(rgba(theme.panel_high))
                    .border_1()
                    .border_color(rgba(self.staff_line()))
                    .flex()
                    .items_center()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&wish_input)
                                .appearance(false)
                                .text_size(px(12.5))
                                .cleanable(true),
                        ),
                    ),
            )
            .child(self.wish_filter_chips(cx));

        let mut list = div()
            .id("staff-wish-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(8.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(4.));

        if wishes.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(18.))
                    .text_size(px(12.))
                    .text_color(rgba(theme.text_tertiary))
                    .child(t("staff.wishes.empty")),
            );
        } else {
            for wish in wishes {
                let selected = focused_wish_id.as_deref() == Some(wish.id.as_str());
                list = list.child(self.render_wish_row(&wish, selected, window, cx));
            }
        }

        div()
            .id("staff-wish-list")
            .debug_selector(|| "staff-wish-list".into())
            .w(px(276.))
            .flex_none()
            .h_full()
            .rounded(px(16.))
            .bg(rgba(theme.panel))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .child(self.render_legacy_archive_section(cx))
    }

    fn render_wish_row(
        &self,
        wish: &Wish,
        selected: bool,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let done = wish.status == WishStatus::Done;
        let map = wish
            .map_id
            .as_deref()
            .and_then(|id| self.staff.ws.maps.get(id));
        let remaining = map.map(|m| compute_metrics(m).remaining_count);
        let has_alert = map.is_some_and(|m| {
            m.nodes.iter().any(|n| {
                matches!(n.status, NodeStatus::WaitingHitl | NodeStatus::Failed)
                    || (n.status == NodeStatus::Running
                        && n.worker_state == Some(NodeWorkerState::FinishedPendingReview))
            })
        });
        let (owner_bg, owner_fg) = if wish.owner == WishOwner::Me {
            (with_alpha(theme.accent_warm, 34), theme.accent_warm)
        } else {
            (with_alpha(theme.accent_cyan, 34), theme.accent_cyan)
        };
        let row_id = format!("staff-wish-row-{}", wish.id);
        let row_sel = row_id.clone();
        let check_id = format!("staff-wish-check-{}", wish.id);
        let hand_id = format!("staff-wish-hand-{}", wish.id);
        let wish_id_select = wish.id.clone();
        let wish_map_id = wish.map_id.clone();
        let wish_id_check = wish.id.clone();
        let wish_id_hand = wish.id.clone();
        let wish_title_hand = wish.title.clone();

        let project_tag = wish
            .project_name_snapshot
            .clone()
            .unwrap_or_else(|| t("staff.wishes.multi_project").to_owned());

        div()
            .id(gpui::SharedString::from(row_id))
            .debug_selector(move || row_sel.clone())
            .px(px(8.))
            .py(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgba(if selected {
                with_alpha(theme.accent_cyan, 130)
            } else {
                0x00000000
            }))
            .bg(rgba(if selected {
                with_alpha(theme.accent_cyan, 24)
            } else {
                0x00000000
            }))
            .hover(move |s| s.bg(rgba(with_alpha(theme.text_primary, 16))))
            .cursor_pointer()
            .flex()
            .items_start()
            .gap(px(8.))
            .on_click(cx.listener(move |app, _, window, cx| {
                app.staff.ws.focused_wish_id = Some(wish_id_select.clone());
                app.staff.ws.focused_map_id = wish_map_id.clone();
                app.staff.ws.selected_node_id = None;
                app.switch_staff_right_mode(StaffRightPaneMode::Staff, cx);
                app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                if f32::from(window.viewport_size().width) < 1180.0 {
                    app.staff.ws.narrow_drawer_open = true;
                }
                cx.notify();
            }))
            .child(
                Button::new(gpui::SharedString::from(check_id))
                    .custom(self.staff_button_style(done, cx))
                    .xsmall()
                    .w(px(22.))
                    .h(px(22.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgba(if done {
                        theme.success
                    } else {
                        with_alpha(theme.text_secondary, 110)
                    }))
                    .child(div().text_size(px(11.)).child(if done { "✓" } else { "" }))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        cx.stop_propagation();
                        app.user_request_toggle_wish(wish_id_check.clone(), cx);
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.5))
                                    .text_color(rgba(if done {
                                        theme.text_tertiary
                                    } else {
                                        theme.text_primary
                                    }))
                                    .when(done, |d| d.line_through())
                                    .child(wish.title.clone()),
                            )
                            .when(has_alert, |r| {
                                r.child(
                                    div()
                                        .size(px(7.))
                                        .flex_none()
                                        .rounded_full()
                                        .bg(rgba(theme.accent_warm)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(4.))
                            .child(
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(rgba(owner_bg))
                                    .text_size(px(10.))
                                    .text_color(rgba(owner_fg))
                                    .child(if wish.owner == WishOwner::Me {
                                        t("staff.wishes.owner_me")
                                    } else {
                                        t("staff.wishes.owner_agent")
                                    }),
                            )
                            .child(
                                div()
                                    .max_w(px(90.))
                                    .truncate()
                                    .text_size(px(10.5))
                                    .text_color(rgba(theme.text_tertiary))
                                    .child(project_tag),
                            )
                            .when_some(remaining, |row, rem| {
                                row.child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(rgba(with_alpha(
                                            if rem == 0 {
                                                theme.success
                                            } else {
                                                theme.accent_cyan
                                            },
                                            30,
                                        )))
                                        .text_size(px(10.))
                                        .text_color(rgba(if rem == 0 {
                                            theme.success
                                        } else {
                                            theme.accent_cyan
                                        }))
                                        .child(tf(
                                            "staff.wishes.remaining",
                                            &[("count", rem.to_string())],
                                        )),
                                )
                            })
                            .when(!done, |row| {
                                row.child(
                                    Button::new(gpui::SharedString::from(hand_id))
                                        .custom(self.staff_link_style(cx))
                                        .xsmall()
                                        .h(px(20.))
                                        .px(px(5.))
                                        .rounded(px(5.))
                                        .label(t("staff.wishes.hand_to_norma"))
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            cx.stop_propagation();
                                            app.staff.ws.attached_wish_id =
                                                Some(wish_id_hand.clone());
                                            app.staff.ws.focused_wish_id =
                                                Some(wish_id_hand.clone());
                                            if let Some(input) = app.staff.input.clone() {
                                                if input.read(cx).value().trim().is_empty() {
                                                    let seed = wish_title_hand.clone();
                                                    input.update(cx, |s, cx| {
                                                        s.set_value(seed, window, cx)
                                                    });
                                                }
                                                input.focus_handle(cx).focus(window, cx);
                                            }
                                            cx.notify();
                                        })),
                                )
                            }),
                    ),
            )
    }
}
