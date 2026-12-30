//! 事项标题独立折行，时间与操作菜单保持固定宽度。
use super::workspace_state::StaffRightPaneMode;
use super::*;
use brain::knowledge_map::MapMetrics;
use gpui::{div, prelude::*, px, rgba, Animation, AnimationExt, AnyElement, Div};
use norma::protocol::{NodeStatus, Wish, WishOwner, WishStatus};
use ui::component::StyledExt;
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_wish_row(
        &self,
        wish: &Wish,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.staff_theme();
        let done = wish.status == WishStatus::Done;
        let map = wish
            .map_id
            .as_deref()
            .and_then(|id| self.staff.ws.maps.get(id));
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
        let wish_id = wish.id.clone();
        let wish_id_check = wish.id.clone();

        let map_id = wish.map_id.clone();
        let row_id = format!("staff-wish-row-{}", wish.id);
        let check_id = format!("staff-wish-check-{}", wish.id);
        let row_bg = if focused { 0x292929ff } else { 0x00000000 };
        let hover_key = wish.id.clone();
        let hover = &self.staff.matters.hover;
        let entered = hover.0.as_ref() == Some(&wish.id);
        let left = hover.1.as_ref() == Some(&wish.id);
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

        let row = div()
            .id(gpui::SharedString::from(row_id))
            .flex_none()
            .px(px(8.))
            .min_h(px(36.))
            .py(px(6.))
            .rounded(px(10.))
            .bg(rgba(row_bg))
            .on_hover(cx.listener(move |app, inside: &bool, _, cx| {
                let state = &mut app.staff.matters.hover;
                if *inside {
                    state.1 = state
                        .0
                        .replace(hover_key.clone())
                        .or_else(|| state.1.take());
                } else if state.0.as_ref() == Some(&hover_key) {
                    state.1 = state.0.take();
                }
                cx.notify();
            }))
            .active(move |s| s.bg(rgba(active_bg)))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(6.))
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
                    .overflow_hidden()
                    .whitespace_normal()
                    .line_clamp(2)
                    .text_size(px(14.))
                    .line_height(px(18.))
                    .child(wish.title.clone()),
            )
            .when(wish.updated_at_ms > 0, |row| {
                row.child(
                    div()
                        .flex_none()
                        .w(px(58.))
                        .whitespace_nowrap()
                        .text_right()
                        .text_size(px(12.))
                        .text_color(rgba(theme.text_secondary))
                        .child(
                            crate::app::brain_host::activity_age(wish.updated_at_ms)
                                .replace(' ', ""),
                        ),
                )
            })
            .child(self.render_wish_row_menu_trigger(wish, focused, running_protected, cx));
        if focused || (!entered && !left) {
            return row.into_any_element();
        }
        let color = move |progress: f32| {
            rgba(with_alpha(
                theme.text_primary,
                (16. * if entered { progress } else { 1. - progress }) as u8,
            ))
        };
        if self.motion.reduce_motion {
            return row.bg(color(1.)).into_any_element();
        }
        row.with_animation(
            gpui::SharedString::from(format!("wish-hover-{}-{entered}", wish.id)),
            Animation::new(std::time::Duration::from_millis(140)),
            move |row, p| row.bg(color(p)),
        )
        .into_any_element()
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
