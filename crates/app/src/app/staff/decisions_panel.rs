//! 右栏「决策记录」标签页：本目标已定夺结论卡、带计数筛选胶囊、3px 语义边条、HH:MM 时间戳与可逆策略开关。

pub(super) use super::decision_card::localized_decision_title;
use super::workspace_state::{DecisionFilter, StaffRightTab};
use super::*;
use gpui::{div, prelude::*, px, rgba, Div, Stateful, Window};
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
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let filter = self.staff.ws.decision_filter;
        let pulse_area = self.staff.ws.project_pulse_filter.clone();
        let focused_map = self.staff.ws.focused_map().cloned();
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
        let count_manual = base_items.iter().filter(|d| !d.autonomous).count();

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
                DecisionFilter::Pending,
                "staff-dec-filter-pending",
                "staff.decisions.pending",
                count_pending,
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
        ];
        let mut filter_bar = div()
            .flex_none()
            .px(px(10.))
            .py(px(8.))
            .bg(rgba(theme.panel))
            .border_b_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(4.));
        for (kind, id, key, cnt) in pills {
            if kind == DecisionFilter::ThisGoal && focused_map_id.is_none() {
                continue;
            }
            let selected = effective_filter == kind;
            let label = if cnt > 0 {
                format!("{} {cnt}", t(key))
            } else {
                t(key).to_owned()
            };
            filter_bar = filter_bar.child(
                Button::new(id)
                    .debug_selector(move || id.to_owned())
                    .custom(self.staff_button_style(selected, cx))
                    .xsmall()
                    .h(px(23.))
                    .px(px(8.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(if selected {
                        self.staff_selected_line()
                    } else {
                        self.staff_line()
                    }))
                    .label(label)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.staff.ws.decision_filter = kind;
                        cx.notify();
                    })),
            );
        }

        let items: Vec<DecisionRecord> = base_items
            .into_iter()
            .filter(|d| match effective_filter {
                DecisionFilter::All => true,
                DecisionFilter::ThisGoal => focused_map_id
                    .is_some_and(|mid| d.map_ref.as_ref().is_some_and(|m| m.map_id == mid)),
                DecisionFilter::Pending => d.state == DecisionState::Pending,
                DecisionFilter::Autonomous => d.autonomous,
                DecisionFilter::Manual => !d.autonomous,
            })
            .cloned()
            .collect();

        let mut list = div()
            .id("staff-decisions-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(10.))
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
                            app.staff.ws.focused_map_id = Some(m_id.clone());
                            app.staff.ws.selected_node_id = Some(n_id.clone());
                            app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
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
                    .child(t("staff.decisions.empty")),
            );
        } else {
            for rec in items {
                list = list.child(self.render_decision_card(rec, cx));
            }
        }

        div()
            .id("staff-decisions-tab")
            .debug_selector(|| "staff-decisions-tab".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(filter_bar)
            .child(list)
    }
}
