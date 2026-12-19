//! 右栏「全局雷达」标签页：工作空间 KPI、跨项目活跃 Worker 墙（区分幕僚托管与画布自建卡）。

use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Stateful, Window};
use norma::protocol::WishStatus;
use runtime::AgentTaskState;
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::text as t;
use ui::icons::with_alpha;

struct ActiveWorkerCard {
    area_id: String,
    project_name: String,
    card_id: u64,
    name: String,
    staff_owned: bool,
    waiting_question: bool,
}

impl MultisoulApp {
    pub(super) fn render_radar_tab(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let workers = self.collect_workspace_active_workers(cx);
        let open_wishes = self
            .staff
            .ws
            .wishes
            .iter()
            .filter(|w| w.status != WishStatus::Done)
            .count();
        let pending_dec = self.staff.ws.pending_decision_count();
        let total_dec = self.staff.ws.decisions.len();

        let kpis = div()
            .flex_none()
            .p(px(10.))
            .grid()
            .grid_cols(2)
            .gap(px(8.))
            .child(self.radar_kpi_card(t("staff.radar.kpi_wishes"), open_wishes, theme.accent_cyan))
            .child(self.radar_kpi_card(t("staff.radar.kpi_workers"), workers.len(), theme.success))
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
            .px(px(10.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_semibold()
                    .text_color(rgba(theme.text_secondary))
                    .child(t("staff.radar.workers_heading")),
            );

        if workers.is_empty() {
            body = body.child(
                div()
                    .p(px(16.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgba(self.staff_line()))
                    .text_size(px(12.))
                    .text_color(rgba(theme.text_tertiary))
                    .child(t("staff.radar.empty")),
            );
        } else {
            let mut grid = div().grid().grid_cols(2).gap(px(8.));
            for wk in workers {
                let area = wk.area_id.clone();
                let card_id = wk.card_id;
                let btn_id = format!("staff-radar-loc-{area}-{card_id}");
                let (badge_key, badge_col) = if wk.staff_owned {
                    ("staff.radar.staff_owned", theme.accent_cyan)
                } else {
                    ("staff.radar.self_created", theme.accent_violet)
                };
                grid = grid.child(
                    div()
                        .p(px(9.))
                        .rounded(px(10.))
                        .bg(rgba(theme.panel_high))
                        .border_1()
                        .border_color(rgba(if wk.waiting_question {
                            with_alpha(theme.accent_warm, 140)
                        } else {
                            self.staff_line()
                        }))
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .flex_1()
                                        .truncate()
                                        .text_size(px(12.))
                                        .font_medium()
                                        .child(wk.name),
                                )
                                .child(
                                    div()
                                        .px(px(5.))
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgba(with_alpha(badge_col, 32)))
                                        .text_size(px(9.5))
                                        .text_color(rgba(badge_col))
                                        .child(t(badge_key)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(10.5))
                                        .text_color(rgba(theme.text_tertiary))
                                        .child(wk.project_name),
                                )
                                .child(
                                    Button::new(gpui::SharedString::from(btn_id))
                                        .custom(self.staff_link_style(cx))
                                        .xsmall()
                                        .h(px(20.))
                                        .px(px(5.))
                                        .label(t("staff.radar.locate"))
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.set_staff_mode(false, window, cx);
                                            app.locate_desktop_agent(&area, card_id, window, cx);
                                        })),
                                ),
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
            .child(kpis)
            .child(body)
    }

    fn radar_kpi_card(&self, label: &'static str, value: usize, color: u32) -> Div {
        let theme = self.staff_theme();
        div()
            .p(px(10.))
            .rounded(px(10.))
            .bg(rgba(theme.panel_high))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.text_secondary))
                    .child(label),
            )
            .child(
                div()
                    .text_size(px(18.))
                    .font_semibold()
                    .text_color(rgba(color))
                    .child(value.to_string()),
            )
    }

    fn collect_workspace_active_workers(&self, cx: &gpui::App) -> Vec<ActiveWorkerCard> {
        let Some(ws_id) = self.desktop_workspace.active_id.as_deref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for area in self
            .desktop_workspace
            .areas
            .iter()
            .filter(|a| a.desktop_workspace_id == ws_id)
        {
            let Some(entity) = self
                .desktop_workspace
                .sessions
                .get(&(ws_id.to_owned(), area.id.clone()))
            else {
                continue;
            };
            let project = entity.read(cx);
            for node in project.runtime.document.nodes() {
                let Some(state) = project.runtime.agent_task_state(node.id) else {
                    continue;
                };
                if !matches!(
                    state,
                    AgentTaskState::Thinking
                        | AgentTaskState::RunningTool { .. }
                        | AgentTaskState::WaitingApproval { .. }
                        | AgentTaskState::WaitingQuestion
                ) {
                    continue;
                }
                let staff_owned = project.runtime.staff_dispatch_id(node.id).is_some();
                out.push(ActiveWorkerCard {
                    area_id: area.id.clone(),
                    project_name: area.display_name.clone(),
                    card_id: node.id,
                    name: node.kind.display_title(),
                    staff_owned,
                    waiting_question: matches!(state, AgentTaskState::WaitingQuestion),
                });
            }
        }
        // D22：幕僚托管 Worker 排在前面，画布自建卡紧随其后并标注「自建」。
        out.sort_by_key(|w| (!w.staff_owned, w.area_id.clone(), w.card_id));
        out
    }
}
