use super::*;
use gpui::{div, prelude::*, px, rgba, Div};
use norma::protocol::WishStatus;
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::text as t;
impl MultisoulApp {
    pub(super) fn matter_heading(&self, cx: &mut Context<Self>) -> Option<Div> {
        let wish = self.staff.ws.chat_wish()?;
        let theme = self.staff_theme();
        let mut head = div().flex().flex_col().gap(px(8.));
        if let Some(m) = self.staff.ws.focused_map() {
            if !m.delivery.versions.is_empty() {
                let open = self.staff.matters.expanded;
                let count = self
                    .staff
                    .ws
                    .messages
                    .iter()
                    .filter(|r| {
                        r.intent.as_ref().and_then(|i| i.wish_id()) == Some(wish.id.as_str())
                            && !matches!(
                                r.intent,
                                Some(norma::protocol::MessageIntent::ExplainNode { .. })
                            )
                            && r.at_ms <= m.updated_at_ms
                    })
                    .count();
                head = head
                    .py(px(32.))
                    .gap(px(12.))
                    .text_color(rgba(theme.text_primary))
                    .items_start()
                    .child(
                        Button::new("matter-history")
                            .custom(self.staff_link_style(cx))
                            .small()
                            .px(px(0.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(rgba(theme.text_secondary))
                                    .child(format!(
                                        "{}  {}",
                                        if open { "⌃" } else { "⌄" },
                                        ui::i18n::format(
                                            if open {
                                                "staff.matter.hide_count"
                                            } else {
                                                "staff.matter.show_count"
                                            },
                                            &[("count", count.to_string())]
                                        )
                                    )),
                            )
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.matters.expanded = !app.staff.matters.expanded;
                                cx.notify();
                            })),
                    )
                    .pb(px(12.));
            }
        }
        Some(head)
    }

    pub(super) fn delivery_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        let wish = self.staff.ws.chat_wish()?;
        let m = self
            .staff
            .ws
            .focused_map()
            .filter(|m| m.wish_id == wish.id)?;
        let last = m.delivery.versions.last()?;
        let open = self.staff.matters.expanded;
        let theme = self.staff_theme();
        let mut summary = div()
            .id("matter-final")
            .when(!open, |el| el.overflow_y_scroll().max_h(px(192.)))
            .text_size(px(15.))
            .line_height(px(25.))
            .whitespace_normal()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .text_size(px(14.))
                    .font_semibold()
                    .pb(px(6.))
                    .child(
                        gpui::img(crate::assets::NORMA_CALM_ASSET)
                            .size(px(30.))
                            .rounded_full()
                            .object_fit(gpui::ObjectFit::Cover),
                    )
                    .child("Norma")
                    .when(
                        m.delivery.target.is_some() || m.delivery.versions.len() > 1,
                        |row| {
                            row.child(format!(
                                "{} #{}",
                                t(if m.delivery.target.is_some() {
                                    "staff.matter.previous"
                                } else {
                                    "staff.matter.current"
                                }),
                                last.revision
                            ))
                        },
                    ),
            )
            .child(last.report.clone());
        for version in m.delivery.versions.iter().rev() {
            if version.revision != last.revision {
                if !open {
                    break;
                }
                summary = summary.child(
                    div()
                        .pt(px(12.))
                        .text_color(rgba(theme.text_secondary))
                        .child(format!(
                            "{} #{} · {}",
                            t("staff.matter.historical"),
                            version.revision,
                            version.report
                        )),
                );
            }
            for (idx, path) in version.files.keys().enumerate() {
                let key = (version.revision, path.clone());
                let owner = self.current_staff_image_key();
                summary = summary.child(
                    div().pt(px(if open { 8. } else { 22. })).flex().child(
                        Button::new(gpui::SharedString::from(format!(
                            "delivery-file-{}-{idx}",
                            version.revision
                        )))
                        .custom(self.staff_link_style(cx))
                        .small()
                        .px(px(0.))
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap(px(6.))
                                .text_color(rgba(theme.text_secondary))
                                .child(
                                    gpui::svg()
                                        .path("icons/file-document.svg")
                                        .text_color(rgba(theme.text_secondary))
                                        .size(px(16.)),
                                )
                                .child(div().underline().truncate().child(path.clone())),
                        )
                        .on_click(cx.listener(
                            move |app, _, window, cx| {
                                if app.current_staff_image_key() != owner {
                                    return;
                                }
                                app.switch_staff_right_mode(
                                    workspace_state::StaffRightPaneMode::Staff,
                                    cx,
                                );
                                app.staff.matters.preview = Some(key.clone());
                                if f32::from(window.viewport_size().width) < 1180. {
                                    app.staff.ws.narrow_drawer_open = true;
                                } else {
                                    app.staff.ws.right_pane_open = true;
                                }
                                cx.notify();
                            },
                        )),
                    ),
                );
            }
        }
        if wish.status == WishStatus::Done && !open {
            summary = summary.pb(px(6.));
        }
        Some(div().w_full().child(summary.w_full()))
    }
    pub(super) fn preview_delivery(&self) -> Option<gpui::Stateful<Div>> {
        let (revision, path) = self.staff.matters.preview.as_ref()?;
        let wish = self.staff.ws.chat_wish()?;
        let map = self
            .staff
            .ws
            .focused_map()
            .filter(|m| m.wish_id == wish.id)?;
        let text = map
            .delivery
            .versions
            .iter()
            .find(|v| v.revision == *revision)?
            .files
            .get(path)?;
        Some(Self::delivery_file_body(
            &format!("#{revision} · {path}"),
            text,
        ))
    }

    fn delivery_file_body(path: &str, text: &str) -> gpui::Stateful<Div> {
        div()
            .id("delivery-preview")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(16.))
            .whitespace_normal()
            .child(div().font_semibold().pb(px(12.)).child(path.to_owned()))
            .child(text.to_owned())
    }

    pub(super) fn delivery_files(
        &self,
        map: &norma::protocol::KnowledgeMap,
        selected: Option<&norma::protocol::MapNode>,
        mut list: gpui::Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        use norma::protocol::{MapNodeCategory, NodeStatus};
        use ui::i18n::text as t;
        let theme = self.staff_theme();
        let latest = map.delivery.versions.last();
        let mut paths = std::collections::BTreeSet::new();
        for n in &map.nodes {
            if selected.is_none_or(|s| s.id == n.id)
                && n.category != MapNodeCategory::Destination
                && n.status != NodeStatus::Excluded
            {
                paths.extend(n.artifact_refs.iter().cloned());
            }
        }
        if selected.is_none() {
            if let Some(v) = latest {
                paths.extend(v.files.keys().cloned());
            }
        }
        if let (Some(v), Some((rev, path))) = (latest, &self.staff.matters.file_preview) {
            if *rev == v.revision && paths.contains(path) {
                if let Some(contents) = v.files.get(path) {
                    return Self::delivery_file_body(&format!("#{rev} · {path}"), contents);
                }
            }
        }
        if paths.is_empty() {
            list = list.child(t("staff.matter.empty"));
        }
        for (idx, path) in paths.into_iter().enumerate() {
            let row = div()
                .flex_none()
                .py(px(8.))
                .whitespace_normal()
                .child(path.clone());
            if let Some(v) = latest.filter(|v| v.files.contains_key(&path)) {
                let key = (v.revision, path);
                list = list.child(
                    row.id(("file", idx))
                        .cursor_pointer()
                        .underline()
                        .hover(|s| s.bg(rgba(theme.panel_high)))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.staff.matters.file_preview = Some(key.clone());
                            cx.notify();
                        })),
                );
            } else {
                list = list.child(row);
            }
        }

        list
    }
}
