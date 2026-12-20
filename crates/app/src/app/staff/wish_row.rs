//! 左侧愿望清单单行卡片（18px 圆形状态环、项目圆点、剩 N 项胶囊、悬停「交给 Norma」）与分组标题。

use super::appearance::project_dot_color;
use super::workspace_state::{StaffRightPaneMode, StaffRightTab};
use super::*;
use brain::knowledge_map::compute_metrics;
use gpui::{div, prelude::*, px, rgba, Div, Focusable, Stateful};
use norma::protocol::{NodeStatus, NodeWorkerState, Wish, WishOwner, WishStatus};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_wish_row(
        &self,
        wish: &Wish,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let done = wish.status == WishStatus::Done;
        let map = wish
            .map_id
            .as_deref()
            .and_then(|id| self.staff.ws.maps.get(id));
        let metrics = map.map(compute_metrics);
        let has_running =
            map.is_some_and(|m| m.nodes.iter().any(|n| n.status == NodeStatus::Running));
        let has_alert = map.is_some_and(|m| {
            m.nodes
                .iter()
                .any(|n| matches!(n.status, NodeStatus::WaitingHitl | NodeStatus::Failed))
        });
        let has_review = map.is_some_and(|m| {
            m.nodes.iter().any(|n| {
                n.status == NodeStatus::Running
                    && n.worker_state == Some(NodeWorkerState::FinishedPendingReview)
            })
        });
        let running_protected = self.staff.ws.wish_running_protection(&wish.id).is_some();
        let projects = self.workspace_projects_summary(cx);
        let (project_tag, dot_col) = wish
            .area_id
            .as_deref()
            .and_then(|id| {
                projects
                    .iter()
                    .enumerate()
                    .find(|(_, p)| p.area_id == id)
                    .map(|(i, p)| (p.name.clone(), Some(project_dot_color(theme, i))))
            })
            .unwrap_or_else(|| (t("staff.wishes.multi_project").to_owned(), None));

        let wish_id = wish.id.clone();
        let wish_id_check = wish.id.clone();
        let wish_id_hand = wish.id.clone();
        let wish_title_hand = wish.title.clone();
        let map_id = wish.map_id.clone();
        let map_id_hand = wish.map_id.clone();
        let row_id = format!("staff-wish-row-{}", wish.id);
        let group_name = gpui::SharedString::from(format!("wish-grp-{}", wish.id));
        let check_id = format!("staff-wish-check-{}", wish.id);
        let hand_id = format!("staff-wish-hand-{}", wish.id);

        let (owner_bg, owner_fg) = match wish.owner {
            WishOwner::Me => (with_alpha(theme.accent_warm, 30), theme.accent_warm),
            WishOwner::Agent => (with_alpha(theme.accent, 28), theme.accent),
        };
        let row_bg = if focused {
            self.staff_selected_bg()
        } else {
            0x00000000
        };
        let hover_bg = if focused {
            with_alpha(theme.accent, 56)
        } else {
            with_alpha(theme.text_primary, 16)
        };
        let active_bg = if focused {
            with_alpha(theme.accent, 74)
        } else {
            with_alpha(theme.text_primary, 28)
        };

        let ring = {
            let (ring_bg, ring_border, dashed, inner_dot) = if done {
                (theme.success, theme.success, false, None)
            } else if has_alert {
                (
                    0x00000000,
                    theme.accent_warm,
                    false,
                    Some(theme.accent_warm),
                )
            } else if has_review {
                (
                    0x00000000,
                    theme.accent_violet,
                    false,
                    Some(theme.accent_violet),
                )
            } else if has_running {
                (
                    0x00000000,
                    theme.accent_cyan,
                    false,
                    Some(theme.accent_cyan),
                )
            } else if wish.owner == WishOwner::Agent {
                (0x00000000, with_alpha(theme.accent, 180), true, None)
            } else {
                (
                    0x00000000,
                    with_alpha(theme.text_tertiary, 180),
                    false,
                    None,
                )
            };
            div()
                .id(gpui::SharedString::from(check_id))
                .size(px(18.))
                .mt(px(1.))
                .flex_none()
                .rounded_full()
                .bg(rgba(ring_bg))
                .border_1()
                .when(dashed, |d| d.border_dashed())
                .border_color(rgba(ring_border))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .when(done, |d| {
                    d.text_size(px(11.))
                        .font_bold()
                        .text_color(rgba(theme.graphite))
                        .child("✓")
                })
                .when_some(inner_dot, |d, col| {
                    d.child(div().size(px(6.)).rounded_full().bg(rgba(col)))
                })
                .on_click(cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.user_request_toggle_wish(wish_id_check.clone(), cx);
                }))
        };

        div()
            .id(gpui::SharedString::from(row_id))
            .flex_none()
            .group(group_name.clone())
            .px(px(8.))
            .py(px(7.))
            .rounded(px(10.))
            .bg(rgba(row_bg))
            .border_1()
            .border_color(rgba(if focused {
                self.staff_selected_line()
            } else {
                0x00000000
            }))
            .hover(move |s| s.bg(rgba(hover_bg)))
            .active(move |s| s.bg(rgba(active_bg)))
            .cursor_pointer()
            .flex()
            .items_start()
            .gap(px(8.))
            .on_click(cx.listener(move |app, _, _, cx| {
                app.staff.ws.focused_wish_id = Some(wish_id.clone());
                app.staff.ws.focused_map_id = map_id.clone();
                app.staff.ws.selected_node_id = None;
                app.switch_staff_right_mode(StaffRightPaneMode::Staff, cx);
                app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                cx.notify();
            }))
            .child(ring)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_start()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_normal()
                                    .text_size(px(12.5))
                                    .font_medium()
                                    .line_height(gpui::relative(1.3))
                                    .text_color(rgba(if done {
                                        theme.text_tertiary
                                    } else {
                                        theme.text_primary
                                    }))
                                    .when(done, |d| d.line_through())
                                    .child(wish.title.clone()),
                            )
                            .child(self.render_wish_row_menu_trigger(
                                wish,
                                focused,
                                running_protected,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(5.))
                            .child(
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(rgba(owner_bg))
                                    .text_size(px(9.5))
                                    .font_semibold()
                                    .text_color(rgba(owner_fg))
                                    .child(if wish.owner == WishOwner::Me {
                                        t("staff.wishes.owner_me")
                                    } else {
                                        t("staff.wishes.owner_agent")
                                    }),
                            )
                            .when_some(dot_col, |r, dot| {
                                r.child(div().size(px(6.)).rounded_full().bg(rgba(dot)))
                            })
                            .child(
                                div()
                                    .max_w(px(74.))
                                    .truncate()
                                    .text_size(px(10.))
                                    .text_color(rgba(theme.text_tertiary))
                                    .child(project_tag),
                            )
                            .child(match metrics {
                                Some(m) => {
                                    let known_rem = m.known_remaining();
                                    div()
                                        .px(px(5.5))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(rgba(with_alpha(
                                            if m.reached {
                                                theme.success
                                            } else {
                                                theme.accent
                                            },
                                            30,
                                        )))
                                        .text_size(px(9.5))
                                        .font_semibold()
                                        .text_color(rgba(if m.reached {
                                            theme.success
                                        } else {
                                            theme.accent
                                        }))
                                        .child(if m.reached {
                                            t("staff.map.reached_dest").to_owned()
                                        } else if m.fog_count > 0 {
                                            format!(
                                                "{} +{}",
                                                tf(
                                                    "staff.wishes.remaining",
                                                    &[("count", known_rem.to_string())],
                                                ),
                                                m.fog_count
                                            )
                                        } else {
                                            tf(
                                                "staff.wishes.remaining",
                                                &[("count", known_rem.to_string())],
                                            )
                                        })
                                }
                                None if !done && wish.owner == WishOwner::Agent => div()
                                    .px(px(5.5))
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(rgba(with_alpha(theme.accent_violet, 28)))
                                    .text_size(px(9.5))
                                    .text_color(rgba(theme.accent_violet))
                                    .child(t("staff.wishes.chartable")),
                                None => div(),
                            })
                            .when(!done, |row| {
                                row.child(
                                    div()
                                        .opacity(0.)
                                        .group_hover(group_name, |s| s.opacity(1.))
                                        .child(
                                            Button::new(gpui::SharedString::from(hand_id))
                                                .custom(self.staff_link_style(cx))
                                                .xsmall()
                                                .h(px(19.))
                                                .px(px(4.))
                                                .rounded(px(4.))
                                                .label(t("staff.wishes.hand_to_norma"))
                                                .on_click(cx.listener(
                                                    move |app, _, window, cx| {
                                                        cx.stop_propagation();
                                                        app.staff.ws.attached_wish_id =
                                                            Some(wish_id_hand.clone());
                                                        app.staff.ws.focused_wish_id =
                                                            Some(wish_id_hand.clone());
                                                        app.staff.ws.focused_map_id =
                                                            map_id_hand.clone();
                                                        app.staff.ws.selected_node_id = None;
                                                        if let Some(input) = app.staff.input.clone()
                                                        {
                                                            if input
                                                                .read(cx)
                                                                .value()
                                                                .trim()
                                                                .is_empty()
                                                            {
                                                                let seed = wish_title_hand.clone();
                                                                input.update(cx, |s, cx| {
                                                                    s.set_value(seed, window, cx)
                                                                });
                                                            }
                                                            input
                                                                .focus_handle(cx)
                                                                .focus(window, cx);
                                                        }
                                                        cx.notify();
                                                    },
                                                )),
                                        ),
                                )
                            }),
                    ),
            )
    }
}

pub(super) fn section_header(label: &'static str, count: usize, dot: u32, text_color: u32) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .pt(px(6.))
        .pb(px(2.))
        .flex()
        .items_center()
        .gap(px(5.))
        .child(div().size(px(5.)).rounded_full().bg(rgba(dot)))
        .child(
            div()
                .text_size(px(10.5))
                .font_semibold()
                .text_color(rgba(text_color))
                .child(format!("{label}  {count}")),
        )
}
