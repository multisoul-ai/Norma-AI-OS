//! 右栏「全局雷达」标签页：58px 环形总进度 Hero、已建地图目标进度条与 Bloub 宠物活跃 Worker 墙。

use super::appearance::project_dot_color;
use super::workspace_state::StaffRightTab;
use super::*;
use brain::knowledge_map::compute_metrics;
use gpui::{div, prelude::*, px, rgba, Div, Stateful, Window};
use norma::protocol::WishStatus;
use runtime::island::bloub::Mood;
use ui::component::StyledExt;
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_radar_tab(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let workers = self.collect_workspace_active_workers(cx);
        let running_workers = workers
            .iter()
            .filter(|w| !w.waiting_question && !w.pending_review && !w.completed)
            .count();
        let open_wishes = self
            .staff
            .ws
            .wishes
            .iter()
            .filter(|w| w.status == WishStatus::Open)
            .count();
        let pending_dec = self.staff.ws.pending_decision_count();
        let total_dec = self.staff.ws.decisions.len();
        let (mut total_steps, mut done_steps, mut running_steps, mut needs_steps, mut review_steps) =
            (0usize, 0usize, 0usize, 0usize, 0usize);
        for map in self.staff.ws.maps.values() {
            if self.staff.ws.is_map_wish_archived(&map.id) {
                continue;
            }
            let m = compute_metrics(map);
            total_steps += m.active_total();
            done_steps += m.done_count;
            running_steps += m.running_count;
            needs_steps += m.waiting_hitl_count;
            review_steps += m.review_count;
        }
        let pct = (done_steps * 100)
            .checked_div(total_steps)
            .unwrap_or(0)
            .min(100);

        let hero = div()
            .flex_none()
            .p(px(14.))
            .rounded(px(16.))
            .bg(rgba(theme.panel))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .items_center()
            .gap(px(14.))
            .child(self.render_progress_ring(pct, theme.accent, self.staff_field()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_semibold()
                            .text_color(rgba(theme.text_primary))
                            .child(tf(
                                "staff.radar.hero_progress",
                                &[
                                    ("done", done_steps.to_string()),
                                    ("total", total_steps.to_string()),
                                ],
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgba(theme.text_secondary))
                            .child(tf(
                                "staff.radar.hero_breakdown",
                                &[
                                    ("needs", needs_steps.max(pending_dec).to_string()),
                                    ("running", running_steps.max(running_workers).to_string()),
                                    ("review", review_steps.to_string()),
                                ],
                            )),
                    ),
            );

        let kpis = div()
            .flex_none()
            .grid()
            .grid_cols(2)
            .gap(px(8.))
            .child(self.radar_kpi_card(t("staff.radar.kpi_wishes"), open_wishes, theme.accent))
            .child(self.radar_kpi_card(
                t("staff.radar.kpi_workers"),
                running_workers,
                theme.accent_cyan,
            ))
            .child(self.radar_kpi_card(
                t("staff.radar.kpi_pending"),
                pending_dec,
                theme.accent_warm,
            ))
            .child(self.radar_kpi_card(
                t("staff.radar.kpi_decisions"),
                total_dec,
                theme.accent_violet,
            ));

        let mut body = div()
            .id("staff-radar-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(hero)
            .child(kpis);

        let mapped_wishes: Vec<_> = self
            .staff
            .ws
            .wishes
            .iter()
            .filter(|w| w.status != WishStatus::Archived)
            .filter_map(|w| {
                let map = w
                    .map_id
                    .as_deref()
                    .and_then(|id| self.staff.ws.maps.get(id))?;
                Some((w.clone(), map.clone()))
            })
            .collect();
        if !mapped_wishes.is_empty() {
            let mut goals = div().flex_none().flex().flex_col().gap(px(6.)).child(
                div()
                    .text_size(px(11.5))
                    .font_semibold()
                    .text_color(rgba(theme.text_secondary))
                    .child(tf(
                        "staff.radar.mapped_goals",
                        &[("count", mapped_wishes.len().to_string())],
                    )),
            );
            for (idx, (wish, map)) in mapped_wishes.into_iter().enumerate() {
                let m = compute_metrics(&map);
                let active_total = m.active_total();
                let ratio = if active_total > 0 {
                    (m.done_count as f32 / active_total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let known_rem = m.known_remaining();
                let rem_badge = if m.reached {
                    t("staff.map.reached_dest").to_owned()
                } else if m.fog_count > 0 {
                    format!(
                        "{} +{}",
                        tf(
                            "staff.wishes.remaining",
                            &[("count", known_rem.to_string())]
                        ),
                        m.fog_count
                    )
                } else {
                    tf(
                        "staff.wishes.remaining",
                        &[("count", known_rem.to_string())],
                    )
                };
                let (w_id, m_id) = (wish.id.clone(), map.id.clone());
                let dot = project_dot_color(theme, idx);
                goals = goals.child(
                    div()
                        .id(gpui::SharedString::from(format!("radar-goal-{}", map.id)))
                        .p(px(10.))
                        .rounded(px(12.))
                        .bg(rgba(theme.panel))
                        .border_1()
                        .border_color(rgba(self.staff_line()))
                        .hover(move |s| s.border_color(rgba(theme.accent)))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.staff.ws.focused_wish_id = Some(w_id.clone());
                            app.staff.ws.focused_map_id = Some(m_id.clone());
                            app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(div().size(px(7.)).rounded_full().bg(rgba(dot)))
                                        .child(
                                            div()
                                                .flex_1()
                                                .truncate()
                                                .text_size(px(12.5))
                                                .font_medium()
                                                .child(wish.title),
                                        ),
                                )
                                .child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.5))
                                        .rounded_full()
                                        .bg(rgba(self.staff_selected_bg()))
                                        .text_size(px(10.))
                                        .font_semibold()
                                        .text_color(rgba(theme.accent))
                                        .child(rem_badge),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(5.))
                                .rounded_full()
                                .bg(rgba(self.staff_field()))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(ratio))
                                        .rounded_full()
                                        .bg(rgba(theme.accent)),
                                ),
                        ),
                );
            }
            body = body.child(goals);
        }

        body = body.child(
            div()
                .flex_none()
                .text_size(px(11.5))
                .font_semibold()
                .text_color(rgba(theme.text_secondary))
                .child(t("staff.radar.workers_heading")),
        );

        if workers.is_empty() {
            body = body.child(
                div()
                    .flex_none()
                    .p(px(16.))
                    .rounded(px(12.))
                    .bg(rgba(theme.panel))
                    .border_1()
                    .border_color(rgba(self.staff_line()))
                    .text_size(px(12.))
                    .text_color(rgba(theme.text_tertiary))
                    .child(t("staff.radar.empty")),
            );
        } else {
            let mut grid = div().flex_none().grid().grid_cols(2).gap(px(8.));
            for (idx, wk) in workers.into_iter().enumerate() {
                let area = wk.area_id.clone();
                let card_id = wk.card_id;
                let map_ref = wk.map_ref.clone();
                let (status_key, status_col, mood) = if wk.completed {
                    (
                        "staff.map_worker.status_completed",
                        theme.success,
                        Mood::Responded,
                    )
                } else if wk.waiting_question {
                    (
                        "staff.map.status_waiting_hitl",
                        theme.accent_warm,
                        Mood::Waiting,
                    )
                } else if wk.pending_review {
                    (
                        "staff.map.status_pending_review",
                        theme.accent_violet,
                        Mood::Responded,
                    )
                } else {
                    ("staff.map.status_running", theme.accent_cyan, Mood::Working)
                };
                grid = grid.child(
                    div()
                        .id(gpui::SharedString::from(format!("staff-radar-wk-{idx}")))
                        .p(px(10.))
                        .rounded(px(12.))
                        .bg(rgba(theme.panel))
                        .border_1()
                        .border_color(rgba(if wk.waiting_question {
                            with_alpha(theme.accent_warm, 140)
                        } else {
                            self.staff_line()
                        }))
                        .hover(move |s| s.border_color(rgba(theme.accent)))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            if let Some(cid) = card_id {
                                app.set_staff_mode(false, window, cx);
                                app.locate_desktop_agent(&area, cid, window, cx);
                            } else if let Some((mid, nid)) = map_ref.clone() {
                                app.staff.ws.focused_map_id = Some(mid);
                                app.staff.ws.selected_node_id = Some(nid);
                                app.staff.ws.map_worker_drawer_open = true;
                                app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                                cx.notify();
                            }
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(crate::island::pet(
                                            &wk.name,
                                            "claude",
                                            20.0,
                                            mood,
                                            !self.motion.reduce_motion,
                                        ))
                                        .child(
                                            div()
                                                .flex_1()
                                                .truncate()
                                                .text_size(px(12.))
                                                .font_semibold()
                                                .child(wk.name),
                                        ),
                                )
                                .child(
                                    div()
                                        .px(px(5.5))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(rgba(with_alpha(status_col, 32)))
                                        .text_size(px(9.5))
                                        .font_semibold()
                                        .text_color(rgba(status_col))
                                        .child(t(status_key)),
                                ),
                        )
                        .when(!wk.step_hint.is_empty(), |c| {
                            c.child(
                                div()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgba(theme.text_secondary))
                                    .child(wk.step_hint),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(px(10.))
                                .text_color(rgba(theme.text_tertiary))
                                .child(div().truncate().child(wk.project_name))
                                .when(!wk.staff_owned, |r| {
                                    r.child(
                                        div()
                                            .px(px(5.))
                                            .rounded(px(4.))
                                            .bg(rgba(with_alpha(theme.accent_violet, 30)))
                                            .text_color(rgba(theme.accent_violet))
                                            .child(t("staff.radar.self_created")),
                                    )
                                }),
                        ),
                );
            }
            body = body.child(grid);
        }

        div()
            .id("staff-radar-tab")
            .debug_selector(|| "staff-radar-tab".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(body)
    }
}
