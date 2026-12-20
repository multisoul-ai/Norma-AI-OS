//! 工作空间单会话内嵌提案决策卡与知识地图更新胶囊渲染。

use super::workspace_state::{StaffRightPaneMode, StaffRightTab};
use super::*;
use gpui::{div, prelude::*, px, rgba, AnyElement, Div, Stateful};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

impl MultisoulApp {
    /// 聊天流中渲染单条工作空间提案决策卡（高风险/策略拦截或幕僚主动提议时出现）。
    pub(super) fn render_workspace_proposal_card(
        &self,
        proposal_id: u64,
        index: usize,
        pos: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let proposal = self
            .staff
            .ws
            .session_meta
            .as_ref()?
            .active_proposals
            .iter()
            .find(|p| p.id == proposal_id)?;
        let theme = self.staff_theme();
        let archived = self.staff.ws.proposal_wish_archived(proposal_id);
        if archived || proposal.dispatch_id.is_some() || proposal.ignored || proposal.superseded {
            let (status_text, col) = if proposal.dispatch_id.is_some() {
                (t("staff.dispatched"), theme.success)
            } else if archived {
                (t("staff.wishes.section_deleted"), theme.text_tertiary)
            } else if proposal.superseded {
                (t("staff.proposal_superseded_note"), theme.text_tertiary)
            } else {
                (t("staff.ignored"), theme.text_tertiary)
            };
            return Some(
                div()
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(10.))
                    .bg(rgba(self.staff_panel_subtle()))
                    .border_1()
                    .border_color(rgba(self.staff_line()))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgba(theme.text_secondary))
                            .child(proposal.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.))
                            .font_semibold()
                            .text_color(rgba(col))
                            .child(status_text),
                    )
                    .into_any_element(),
            );
        }

        let draft_key = format!("proposal:{proposal_id}");
        let selected_agent = self
            .staff
            .ws
            .approval_agent_draft
            .get(&draft_key)
            .cloned()
            .unwrap_or_else(|| proposal.agent.clone());
        let adopt_agent = selected_agent.clone();
        let id_prefix = format!("staff-ws-prop-{index}-{pos}-{proposal_id}");

        let mut card = div()
            .id(gpui::SharedString::from(format!("{id_prefix}-card")))
            .debug_selector(move || format!("staff-ws-proposal-card-{proposal_id}"))
            .px(px(14.))
            .py(px(12.))
            .rounded(px(14.))
            .bg(rgba(theme.panel_high))
            .border_1()
            .border_color(rgba(with_alpha(theme.accent_warm, 115)))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        div()
                            .px(px(7.))
                            .py(px(1.5))
                            .rounded_full()
                            .bg(rgba(with_alpha(theme.accent_warm, 32)))
                            .text_size(px(10.5))
                            .font_semibold()
                            .text_color(rgba(theme.accent_warm))
                            .child(t("staff.your_decision")),
                    )
                    .when_some(proposal.project_name_snapshot.clone(), |row, proj| {
                        row.child(
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded(px(5.))
                                .bg(rgba(self.staff_field()))
                                .text_size(px(10.5))
                                .text_color(rgba(theme.text_secondary))
                                .child(proj),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_semibold()
                            .text_color(rgba(theme.text_primary))
                            .child(proposal.title.clone()),
                    ),
            );

        if !proposal.why.trim().is_empty() {
            card = card.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgba(theme.text_secondary))
                    .child(proposal.why.clone()),
            );
        }
        card = card
            .child(self.render_agent_choice_pills(draft_key, &selected_agent, &id_prefix, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Button::new(gpui::SharedString::from(format!("{id_prefix}-adopt")))
                            .debug_selector(move || {
                                format!("staff-ws-proposal-adopt-{proposal_id}")
                            })
                            .custom(self.staff_primary_style(cx))
                            .small()
                            .h(px(29.))
                            .px(px(13.))
                            .rounded_full()
                            .label(t("staff.adopt"))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.user_adopt_workspace_proposal(
                                    proposal_id,
                                    Some(adopt_agent.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new(gpui::SharedString::from(format!("{id_prefix}-ignore")))
                            .custom(self.staff_neutral_style(cx))
                            .small()
                            .h(px(29.))
                            .px(px(11.))
                            .rounded_full()
                            .label(t("staff.ignore"))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.user_ignore_workspace_proposal(proposal_id, cx);
                            })),
                    ),
            );
        Some(card.into_any_element())
    }

    pub(super) fn render_map_update_capsule(
        &self,
        summary: &norma::protocol::MapUpdateSummary,
        index: usize,
        pos: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let wish_id = summary.wish_id.clone();
        let map_id = summary.map_id.clone();
        let archived = self.staff.ws.is_map_wish_archived(&map_id);
        let changed = summary.node_ids.clone();
        let cap_id = format!("staff-map-update-capsule-{index}-{pos}");
        let cap_sel = cap_id.clone();
        let cap_key = match summary.api_cmd.as_str() {
            "create" => "staff.chat.map_capsule_create",
            "expand-fog" => "staff.chat.map_capsule_expand_fog",
            "set-node-status" => "staff.chat.map_capsule_status",
            _ => "staff.chat.map_capsule_patch",
        };
        let cmd_tag = format!("map {}", summary.api_cmd);
        let capsule_text = tf(cap_key, &[("rev", summary.rev.to_string())]);
        div()
            .id(gpui::SharedString::from(cap_id))
            .debug_selector(move || cap_sel.clone())
            .px(px(12.))
            .py(px(8.))
            .rounded(px(12.))
            .bg(rgba(theme.panel_high))
            .border_1()
            .border_color(rgba(self.staff_selected_line()))
            .when(!archived, |row| {
                row.hover(move |s| s.border_color(rgba(theme.accent)))
                    .cursor_pointer()
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .when(!archived, |row| {
                row.on_click(cx.listener(move |app, _, window, cx| {
                    if app.staff.ws.is_map_wish_archived(&map_id) {
                        return;
                    }
                    app.staff.ws.focused_wish_id = Some(wish_id.clone());
                    app.staff.ws.focused_map_id = Some(map_id.clone());
                    if let Some(first) = changed.first() {
                        app.staff.ws.selected_node_id = Some(first.clone());
                    }
                    app.staff.ws.mark_nodes_highlighted(&map_id, &changed);
                    app.switch_staff_right_mode(StaffRightPaneMode::Staff, cx);
                    app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                    if f32::from(window.viewport_size().width) < 1180.0 {
                        app.staff.ws.narrow_drawer_open = true;
                    } else {
                        app.staff.ws.right_pane_open = true;
                    }
                    cx.notify();
                }))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(div().size(px(7.)).rounded_full().bg(rgba(theme.accent)))
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(1.5))
                            .rounded(px(5.))
                            .bg(rgba(self.staff_field()))
                            .text_size(px(10.5))
                            .font_medium()
                            .text_color(rgba(theme.accent))
                            .child(cmd_tag),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_medium()
                            .text_color(rgba(theme.text_primary))
                            .child(capsule_text),
                    ),
            )
            .when(!archived, |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(px(11.5))
                        .font_medium()
                        .text_color(rgba(theme.accent))
                        .child(format!("{} →", t("staff.chat.view_on_map"))),
                )
            })
    }
}
