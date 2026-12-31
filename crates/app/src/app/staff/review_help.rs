use super::*;
use gpui::{div, prelude::*, px, rgba, Div};
use norma::protocol::KnowledgeMap;
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable,
};
use ui::i18n::text as t;
use workspace_state::{StaffRightPaneMode, StaffRightTab};

pub(super) fn rounds(map: &KnowledgeMap) -> usize {
    map.delivery.rounds.len()
        + map
            .host_schedule
            .as_ref()
            .map_or(0, brain::knowledge_map::hosted::quality_rounds)
}
impl MultisoulApp {
    pub(super) fn review_notice(&self, cx: &mut Context<Self>) -> Option<Div> {
        let wish = self.staff.ws.chat_wish()?;
        let map = self
            .staff
            .ws
            .focused_map()
            .filter(|m| m.wish_id == wish.id && m.delivery.blocked.is_some())?;
        let key = (
            self.current_staff_image_key()?,
            map.id.clone(),
            map.revision,
        );
        let later = self.staff.matters.later.contains(&key);
        let title = if later {
            "staff.matter.deferred"
        } else if rounds(map) >= 2 {
            "staff.matter.limit"
        } else {
            "staff.matter.rejected"
        };
        let owner = key.clone();
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.))
                .py(px(8.))
                .text_size(px(13.))
                .text_color(rgba(self.staff_theme().accent_warm))
                .child(div().flex_1().min_w_0().whitespace_normal().child(t(title)))
                .child(
                    Button::new("review-view")
                        .custom(self.staff_neutral_style(cx))
                        .small()
                        .label(t("staff.matter.view_issues"))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            if app.current_staff_image_key().as_ref() != Some(&owner.0)
                                || !app
                                    .staff
                                    .ws
                                    .focused_map()
                                    .is_some_and(|m| m.id == owner.1 && m.revision == owner.2)
                            {
                                return;
                            }
                            app.staff.matters.later.remove(&owner);
                            app.switch_staff_right_mode(StaffRightPaneMode::Staff, cx);
                            app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                            app.staff.matters.graph = false;
                            app.staff.matters.preview = None;
                            app.staff.matters.file_preview = None;
                            app.staff.matters.thread = Default::default();
                            app.staff.matters.thread.review = true;
                            app.staff.ws.selected_node_id = app
                                .staff
                                .ws
                                .focused_map()
                                .and_then(|m| {
                                    m.delivery
                                        .defects
                                        .first()
                                        .or(m.delivery.target.as_ref())
                                        .or_else(|| {
                                            m.nodes
                                                .iter()
                                                .find(|n| n.actor == norma::protocol::NodeActor::Ai)
                                                .map(|n| &n.id)
                                        })
                                })
                                .cloned();
                            if f32::from(window.viewport_size().width) < 1180. {
                                app.staff.ws.narrow_drawer_open = true;
                            } else {
                                app.staff.ws.right_pane_open = true;
                            }
                            cx.notify();
                        })),
                )
                .when(!later, |row| {
                    row.child(
                        Button::new("review-later")
                            .custom(self.staff_link_style(cx))
                            .small()
                            .label(t("staff.matter.defer"))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.staff.matters.later.insert(key.clone());
                                cx.notify();
                            })),
                    )
                }),
        )
    }
    pub(super) fn review_details(
        &self,
        map: &KnowledgeMap,
        reason: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let ids = &map.delivery.defects;
        let cause = if ids.len() > 1 && map.delivery.defect_reasons.is_empty() {
            "staff.matter.shared"
        } else {
            "staff.matter.reason"
        };
        div()
            .flex_none()
            .whitespace_normal()
            .text_color(rgba(self.staff_theme().accent_warm))
            .child(format!(
                "{} #{} · {}{}",
                t("staff.matter.rejected"),
                map.revision,
                t(cause),
                reason
            ))
            .children(
                map.nodes
                    .iter()
                    .filter(|n| ids.contains(&n.id))
                    .enumerate()
                    .map(|(index, n)| {
                        let id = n.id.clone();
                        let key = (map.id.clone(), map.revision);
                        let status = if n.status == norma::protocol::NodeStatus::Done {
                            t("staff.matter.failed_review")
                        } else {
                            super::knowledge_map_nodes::node_status_label(
                                n,
                                map.host_schedule.is_some(),
                            )
                        };
                        div()
                            .id(("review-node", index))
                            .mt(px(6.))
                            .p(px(8.))
                            .rounded(px(8.))
                            .bg(rgba(self.staff_field()))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(self.staff_theme().panel_high)))
                            .text_color(rgba(self.staff_theme().text_primary))
                            .child(div().underline().child(n.title.clone()))
                            .child(
                                div()
                                    .pt(px(4.))
                                    .text_size(px(12.))
                                    .text_color(rgba(self.staff_theme().accent_warm))
                                    .child(status),
                            )
                            .children(
                                map.delivery
                                    .defect_reasons
                                    .get(&id)
                                    .filter(|r| r.trim() != reason.trim())
                                    .map(|r| div().pt(px(4.)).child(r.clone())),
                            )
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if app.staff.ws.focused_map().is_some_and(|m| {
                                    m.id == key.0
                                        && m.revision == key.1
                                        && m.delivery.defects.contains(&id)
                                }) {
                                    app.open_matter_thread(id.clone(), cx);
                                }
                            }))
                    }),
            )
            .child(
                div()
                    .pt(px(6.))
                    .text_color(rgba(self.staff_theme().text_secondary))
                    .child(t(if ids.is_empty() {
                        "staff.matter.unknown_issue"
                    } else {
                        "staff.matter.next_action"
                    })),
            )
    }
}

impl MultisoulApp {
    pub(super) fn approval_caption(&self, map: &KnowledgeMap) -> Option<String> {
        let approved_goal = format!(
            "{} · {} #{} · {}",
            self.staff
                .ws
                .chat_wish()
                .filter(|w| w.id == map.wish_id)?
                .title,
            t("staff.matter.approving"),
            map.revision,
            map.destination_summary
        );
        Some(approved_goal)
    }
}
