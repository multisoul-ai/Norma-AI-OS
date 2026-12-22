//! 知识地图辅助区块：6 段堆叠进度条、空态拆解卡片、最近决策预览盒与图例。

use super::decisions_panel::localized_decision_title;
use super::workspace_state::StaffRightTab;
use super::*;
use crate::app::brain_host::workspace_stream::format_hhmm;
use gpui::{div, prelude::*, px, rgba, Div, Stateful};
use norma::protocol::MessageIntent;
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};

impl MultisoulApp {
    pub(super) fn render_stacked_progress_bar(&self, segments: &[(usize, u32)]) -> Div {
        let total: usize = segments.iter().map(|(c, _)| *c).sum();
        let mut bar = div()
            .w_full()
            .h(px(6.))
            .rounded_full()
            .bg(rgba(self.staff_field()))
            .overflow_hidden()
            .flex()
            .gap(px(2.));
        if total == 0 {
            return bar;
        }
        for &(count, color) in segments {
            if count > 0 {
                let mut seg = div().h_full().rounded_full().bg(rgba(color));
                seg.style().flex_grow = Some(count as f32);
                seg.style().flex_basis = Some(px(0.).into());
                bar = bar.child(seg);
            }
        }
        bar
    }

    pub(super) fn render_knowledge_map_empty(
        &self,
        wish: Option<norma::protocol::Wish>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let mut panel = div()
            .id("staff-map-tab")
            .debug_selector(|| "staff-map-tab".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(16.))
            .pb(px(48.))
            .gap(px(12.));
        if let Some(w) = wish {
            let me = w.owner == norma::protocol::WishOwner::Me;
            let done = w.status == norma::protocol::WishStatus::Done;
            let chat_id = w.id.clone();
            let toggle_id = w.id.clone();
            let project = w
                .project_name_snapshot
                .clone()
                .unwrap_or_else(|| t("staff.wishes.multi_project").to_owned());
            let wish_id = w.id.clone();
            let title = w.title.clone();
            let area_id = w.area_id.clone();
            let chart = Button::new("staff-map-chart-btn")
                .debug_selector(|| "staff-map-chart-btn".into())
                .custom(self.staff_primary_style(cx))
                .small()
                .h(px(34.))
                .px(px(16.))
                .rounded_full()
                .label(t("staff.map.chart_button"))
                .on_click(cx.listener(move |app, _, _, cx| {
                    let prompt = tf("staff.map.chart_prompt", &[("title", title.clone())]);
                    app.send_workspace_staff_message(
                        prompt,
                        Some(MessageIntent::ChartMap {
                            wish_id: wish_id.clone(),
                        }),
                        area_id.clone(),
                        cx,
                    );
                }));
            let card = div()
                .flex_none()
                .flex()
                .flex_col()
                .p(px(16.))
                .gap(px(12.))
                .rounded(px(14.))
                .border_1()
                .border_color(rgba(self.staff_line()))
                .bg(rgba(theme.panel))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .text_size(px(11.5))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(rgba(theme.text_secondary))
                                .child(project),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_color(rgba(if me { theme.accent_warm } else { theme.accent }))
                                .child(t(if me {
                                    "staff.wishes.owner_me"
                                } else {
                                    "staff.wishes.owner_agent"
                                })),
                        ),
                )
                .child(
                    div()
                        .text_size(px(15.))
                        .font_semibold()
                        .whitespace_normal()
                        .child(w.title),
                )
                .when_some(w.note.filter(|note| !note.is_empty()), |card, note| {
                    card.child(
                        div()
                            .whitespace_normal()
                            .text_size(px(12.))
                            .text_color(rgba(theme.text_secondary))
                            .child(note),
                    )
                })
                .child(
                    div()
                        .p(px(10.))
                        .rounded(px(10.))
                        .bg(rgba(self.staff_panel_subtle()))
                        .border_1()
                        .border_dashed()
                        .border_color(rgba(self.staff_line_strong()))
                        .whitespace_normal()
                        .text_size(px(12.))
                        .text_color(rgba(theme.text_secondary))
                        .child(t(if me {
                            "staff.wishes.personal_hint"
                        } else {
                            "staff.map.empty_hint"
                        })),
                )
                .when(!done, |card| card.child(chart))
                .child(
                    Button::new("staff-wish-chat")
                        .custom(self.staff_neutral_style(cx))
                        .small()
                        .h(px(32.))
                        .rounded_full()
                        .label(t("staff.wishes.discuss"))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.hand_wish_to_norma(chat_id.clone(), window, cx);
                        })),
                )
                .child(
                    Button::new("staff-wish-complete")
                        .custom(self.staff_button_style(false, cx))
                        .small()
                        .h(px(32.))
                        .rounded_full()
                        .label(t(if done {
                            "staff.wishes.menu_mark_open"
                        } else {
                            "staff.wishes.menu_mark_done"
                        }))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.user_request_toggle_wish(toggle_id.clone(), cx)
                        })),
                );
            panel = panel.child(card);
        }
        panel
    }

    pub(super) fn render_recent_decisions_box(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.staff_theme();
        let recent: Vec<_> = self.staff.ws.decisions.iter().take(2).cloned().collect();
        let mut box_div = div()
            .w_full()
            .flex_none()
            .rounded(px(12.))
            .bg(rgba(theme.panel))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .px(px(12.))
            .py(px(9.))
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_semibold()
                            .text_color(rgba(theme.text_secondary))
                            .child(t("staff.map.recent_decisions")),
                    )
                    .child(
                        Button::new("staff-map-all-decisions")
                            .custom(self.staff_link_style(cx))
                            .xsmall()
                            .h(px(22.))
                            .px(px(6.))
                            .label(t("staff.map.view_all_decisions"))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.ws.right_tab = StaffRightTab::Decisions;
                                cx.notify();
                            })),
                    ),
            );
        for rec in recent {
            box_div = box_div.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .text_size(px(11.5))
                    .text_color(rgba(theme.text_secondary))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgba(theme.text_tertiary))
                            .child(format_hhmm(rec.at_ms)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_color(rgba(theme.text_primary))
                            .child(localized_decision_title(&rec.title)),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgba(theme.text_tertiary))
                            .child(rec.project_name),
                    ),
            );
        }
        box_div
    }
}

pub(super) fn legend_item(dot: u32, label: &'static str, text_color: u32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .child(div().size(px(6.)).rounded_full().bg(rgba(dot)))
        .child(
            div()
                .text_size(px(10.))
                .text_color(rgba(text_color))
                .child(label),
        )
}
