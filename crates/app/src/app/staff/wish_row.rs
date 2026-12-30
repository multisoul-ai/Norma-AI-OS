//! 左侧愿望清单单行卡片（18px 圆形状态环、项目圆点、剩 N 项胶囊、点击归属标签切换负责人）与分组标题。

use super::appearance::project_dot_color;
use super::workspace_state::{PendingWishOp, StaffRightPaneMode};
use super::*;
use brain::knowledge_map::{compute_metrics, MapMetrics};
use gpui::{div, prelude::*, px, rgba, Div, Stateful};
use norma::protocol::{NodeStatus, Wish, WishOwner, WishStatus};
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
        let metrics = map
            .filter(|m| m.delivery.blocked.is_none())
            .map(compute_metrics);
        let has_running = map.is_some_and(|m| {
            m.nodes.iter().any(|n| {
                n.status == NodeStatus::Running
                    && (m.host_schedule.is_some()
                        || !n.stale_worker_node(self.staff.ws.map_worker_runs.get(&m.id)))
            })
        });
        let has_alert = map.is_some_and(|m| {
            m.nodes
                .iter()
                .any(|n| matches!(n.status, NodeStatus::WaitingHitl | NodeStatus::Failed))
        });
        let has_review = map.is_some_and(super::wish_state::map_awaits_review);
        let running_protected = self.staff.ws.wish_running_protection(&wish.id).is_some();
        let projects = self.workspace_projects_summary(cx);
        let dot_col = wish.area_id.as_deref().and_then(|id| {
            projects
                .iter()
                .enumerate()
                .find(|(_, p)| p.area_id == id)
                .map(|(i, _)| project_dot_color(theme, i))
        });

        let wish_id = wish.id.clone();
        let wish_id_check = wish.id.clone();
        let wish_id_owner = wish.id.clone();
        let map_id = wish.map_id.clone();
        let row_id = format!("staff-wish-row-{}", wish.id);
        let check_id = format!("staff-wish-check-{}", wish.id);
        let owner_id = format!("staff-wish-owner-{}", wish.id);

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
                .hover(move |d| d.bg(rgba(with_alpha(theme.accent, 48))))
                .active(move |d| d.bg(rgba(with_alpha(theme.accent, 76))))
                .when(has_review && !has_alert && !done, |d| {
                    d.child(
                        gpui::svg()
                            .path("icons/eye.svg")
                            .size(px(12.))
                            .text_color(rgba(theme.accent_violet)),
                    )
                })
                .when_some(inner_dot.filter(|_| !has_review || has_alert), |d, col| {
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
            .on_click(cx.listener(move |app, _, window, cx| {
                app.staff.ws.attached_wish_id = None;
                app.staff.matters.graph = false;
                app.staff.ws.show_wish(wish_id.clone(), map_id.clone());
                app.switch_staff_right_mode(StaffRightPaneMode::Staff, cx);
                if f32::from(window.viewport_size().width) < 1180. {
                    app.staff.ws.narrow_drawer_open = true;
                    if super::sidebar_width(window) == 0. {
                        app.staff.sidebar_open = false;
                    }
                } else {
                    app.staff.ws.right_pane_open = true;
                }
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
                            .whitespace_normal()
                            .text_size(px(12.5))
                            .line_height(gpui::relative(1.35))
                            .text_color(rgba(if done {
                                theme.text_tertiary
                            } else {
                                theme.text_primary
                            }))
                            .child(wish.title.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(5.))
                            .child(
                                Button::new(gpui::SharedString::from(owner_id))
                                    .custom(
                                        self.staff_button_style(false, cx)
                                            .color(rgba(owner_bg).into())
                                            .foreground(rgba(owner_fg).into()),
                                    )
                                    .xsmall()
                                    .h(px(18.))
                                    .px(px(5.))
                                    .rounded(px(4.))
                                    .tooltip(t("staff.wishes.switch_owner"))
                                    .child(div().text_size(px(10.)).font_semibold().child(t(
                                        if wish.owner == WishOwner::Me {
                                            "staff.wishes.owner_me"
                                        } else {
                                            "staff.wishes.owner_agent"
                                        },
                                    )))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(ws_id) = app.desktop_workspace.active_id.clone()
                                        {
                                            app.enqueue_wish_op(
                                                PendingWishOp::ToggleOwner {
                                                    ws_id,
                                                    wish_id: wish_id_owner.clone(),
                                                },
                                                cx,
                                            );
                                        }
                                    })),
                            )
                            .when_some(metrics, |row, m| {
                                let color = if m.reached {
                                    theme.success
                                } else {
                                    theme.accent
                                };
                                row.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(3.))
                                        .px(px(5.5))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(rgba(with_alpha(color, 30)))
                                        .text_size(px(10.))
                                        .font_semibold()
                                        .text_color(rgba(color))
                                        .child(branch_icon(color))
                                        .child(remaining_label(&m)),
                                )
                            })
                            .when(
                                map.is_none() && !done && wish.owner == WishOwner::Agent,
                                |row| {
                                    row.child(
                                        div()
                                            .px(px(5.5))
                                            .py(px(1.))
                                            .rounded_full()
                                            .bg(rgba(with_alpha(theme.accent_violet, 28)))
                                            .text_size(px(10.))
                                            .text_color(rgba(theme.accent_violet))
                                            .child(t("staff.wishes.chartable")),
                                    )
                                },
                            )
                            .when(wish.updated_at_ms > 0, |row| {
                                row.child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(rgba(theme.text_secondary))
                                        .child(crate::app::brain_host::activity_age(
                                            wish.updated_at_ms,
                                        )),
                                )
                            })
                            .when_some(dot_col, |r, dot| {
                                r.child(div().size(px(6.)).rounded_full().bg(rgba(dot)))
                            }),
                    ),
            )
            .child(self.render_wish_row_menu_trigger(wish, focused, running_protected, cx))
    }
}

pub(super) fn remaining_label(m: &MapMetrics) -> String {
    if m.reached {
        t("staff.map.reached_dest").to_owned()
    } else {
        tf(
            if m.fog_count > 0 {
                "staff.wishes.distance_fog"
            } else {
                "staff.wishes.distance"
            },
            &[
                ("count", m.known_remaining().to_string()),
                ("fog", m.fog_count.to_string()),
            ],
        )
    }
}

fn branch_icon(color: u32) -> impl IntoElement {
    gpui::svg()
        .path("icons/branch.svg")
        .size(px(11.))
        .text_color(rgba(color))
}

pub(super) fn section_header(
    label: &'static str,
    count: usize,
    mapped: bool,
    text_color: u32,
) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .pt(px(10.))
        .pb(px(3.))
        .flex()
        .items_center()
        .gap(px(5.))
        .when(mapped, |row| row.child(branch_icon(text_color)))
        .child(
            div()
                .text_size(px(10.5))
                .font_semibold()
                .text_color(rgba(text_color))
                .child(format!("{label}  {count}")),
        )
}
