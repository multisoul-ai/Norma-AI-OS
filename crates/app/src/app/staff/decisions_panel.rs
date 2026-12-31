//! 右栏「决策记录」标签页：本目标已定夺结论卡、带计数筛选胶囊、3px 语义边条、HH:MM 时间戳与可逆策略开关。

pub(super) use super::decision_card::localized_decision_title;
use super::workspace_state::DecisionFilter;
use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Stateful};
use norma::protocol::{DecisionRecord, DecisionState};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_decisions_tab(
        &self,
        radar: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let filter = if radar {
            self.staff.ws.radar_filter
        } else {
            self.staff.ws.decision_filter
        };
        let pulse_area = self.staff.ws.project_pulse_filter.clone();
        let focused_map = self.staff.ws.focused_map().filter(|_| !radar);
        let focused_map_id = focused_map.as_ref().map(|m| m.id.as_str());
        let effective_filter = if filter == DecisionFilter::ThisGoal && focused_map_id.is_none() {
            DecisionFilter::All
        } else {
            filter
        };

        let base_items: Vec<&DecisionRecord> = self
            .staff
            .ws
            .decisions
            .iter()
            .filter(|d| {
                if !radar {
                    return d.map_ref.as_ref().is_some_and(|r| {
                        Some(r.map_id.as_str()) == focused_map_id
                            && self
                                .staff
                                .ws
                                .selected_node_id
                                .as_ref()
                                .is_none_or(|id| id == &r.node_id)
                    });
                }
                pulse_area
                    .as_deref()
                    .is_none_or(|area| d.area_id.as_deref() == Some(area))
            })
            .collect();

        let count_all = base_items.len();
        let count_goal = focused_map_id.map_or(0, |mid| {
            base_items
                .iter()
                .filter(|d| d.map_ref.as_ref().is_some_and(|m| m.map_id == mid))
                .count()
        });
        let count_pending = base_items
            .iter()
            .filter(|d| d.state == DecisionState::Pending)
            .count();
        let count_auto = base_items.iter().filter(|d| d.autonomous).count();
        let count_manual = base_items
            .iter()
            .filter(|d| {
                d.actor == norma::protocol::DecisionActor::User && d.state != DecisionState::Pending
            })
            .count();

        let pills = [
            (
                DecisionFilter::All,
                "staff-dec-filter-all",
                "staff.decisions.all",
                count_all,
            ),
            (
                DecisionFilter::ThisGoal,
                "staff-dec-filter-goal",
                "staff.decisions.this_goal",
                count_goal,
            ),
            (
                DecisionFilter::Autonomous,
                "staff-dec-filter-auto",
                "staff.decisions.autonomous",
                count_auto,
            ),
            (
                DecisionFilter::Manual,
                "staff-dec-filter-manual",
                "staff.decisions.manual",
                count_manual,
            ),
            (
                DecisionFilter::Pending,
                "staff-dec-filter-pending",
                "staff.decisions.pending",
                count_pending,
            ),
        ];
        let mut filter_bar = div()
            .flex_none()
            .when(!radar, |bar| {
                bar.px(px(10.))
                    .py(px(8.))
                    .bg(rgba(theme.panel))
                    .border_b_1()
                    .border_color(rgba(self.staff_line()))
            })
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(4.));
        for (kind, id, key, cnt) in pills {
            if kind == DecisionFilter::ThisGoal && focused_map_id.is_none() {
                continue;
            }
            let selected = effective_filter == kind;
            let label = format!("{} {cnt}", t(key));
            filter_bar = filter_bar.child(
                Button::new(id)
                    .debug_selector(move || id.to_owned())
                    .custom(if selected {
                        self.staff_button_style(true, cx)
                    } else {
                        self.staff_neutral_style(cx)
                    })
                    .xsmall()
                    .h(px(23.))
                    .px(px(6.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(if selected {
                        self.staff_selected_line()
                    } else {
                        0x00000000
                    }))
                    .label(label)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if radar {
                            app.staff.ws.radar_filter = kind;
                        } else {
                            app.staff.ws.decision_filter = kind;
                        }
                        cx.notify();
                    })),
            );
        }

        let items: Vec<&DecisionRecord> = base_items
            .into_iter()
            .filter(|d| match effective_filter {
                DecisionFilter::All => true,
                DecisionFilter::ThisGoal => focused_map_id
                    .is_some_and(|mid| d.map_ref.as_ref().is_some_and(|m| m.map_id == mid)),
                DecisionFilter::Pending => d.state == DecisionState::Pending,
                DecisionFilter::Autonomous => d.autonomous,
                DecisionFilter::Manual => {
                    d.actor == norma::protocol::DecisionActor::User
                        && d.state != DecisionState::Pending
                }
            })
            .collect();

        let mut list = div()
            .id("staff-decisions-scroll")
            .when(!radar, |list| {
                list.flex_1().min_h_0().overflow_y_scroll().p(px(10.))
            })
            .when(radar, |list| list.flex_none())
            .flex()
            .flex_col()
            .gap(px(8.));

        if let Some(map) = focused_map
            .as_ref()
            .filter(|m| !m.decisions_so_far.is_empty())
        {
            let mut card = div()
                .flex_none()
                .p(px(12.))
                .rounded(px(12.))
                .bg(rgba(theme.panel))
                .border_1()
                .border_color(rgba(with_alpha(theme.success, 90)))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_semibold()
                        .text_color(rgba(theme.success))
                        .child(tf(
                            "staff.decisions.conclusions_title",
                            &[("count", map.decisions_so_far.len().to_string())],
                        )),
                );
            for gist in &map.decisions_so_far {
                let (m_id, n_id) = (map.id.clone(), gist.node_id.clone());
                card = card.child(
                    div()
                        .id(gpui::SharedString::from(format!(
                            "dec-gist-{}",
                            gist.node_id
                        )))
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(7.))
                        .bg(rgba(self.staff_panel_subtle()))
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgba(with_alpha(theme.accent, 22))))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.staff.ws.show_map_node(m_id.clone(), n_id.clone());
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_medium()
                                .text_color(rgba(theme.text_primary))
                                .child(format!("✓ {}", gist.title)),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgba(theme.text_secondary))
                                .child(gist.summary.clone()),
                        ),
                );
            }
            list = list.child(card);
        }

        if items.is_empty() {
            list = list.child(
                div()
                    .flex_none()
                    .px(px(12.))
                    .py(px(24.))
                    .text_size(px(12.))
                    .text_color(rgba(theme.text_tertiary))
                    .child(t(if count_all == 0 {
                        "staff.decisions.empty"
                    } else {
                        "staff.decisions.no_match"
                    })),
            );
        } else {
            let projects = self.workspace_projects_summary(cx);
            for rec in items {
                let color = projects
                    .iter()
                    .position(|p| rec.area_id.as_ref() == Some(&p.area_id))
                    .map(|i| super::appearance::project_dot_color(theme, i));
                list = list.child(self.render_decision_card(rec, color, cx));
            }
        }

        div()
            .id("staff-decisions-tab")
            .debug_selector(|| "staff-decisions-tab".into())
            .when(!radar, |box_| box_.flex_1().min_h_0())
            .flex()
            .flex_col()
            .when(radar, |box_| {
                box_.flex_none().gap(px(8.)).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgba(theme.text_secondary))
                                .font_semibold()
                                .child(tf(
                                    "staff.radar.decisions",
                                    &[("count", count_all.to_string())],
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgba(theme.text_tertiary))
                                .child(t("staff.radar.decision_hint")),
                        ),
                )
            })
            .child(filter_bar)
            .child(list)
    }
}
