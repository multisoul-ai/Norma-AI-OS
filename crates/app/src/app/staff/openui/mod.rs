//! Read-only staff previews. A view is owned by the session which supplied the message.
use super::MultisoulApp;
use gpui::{div, prelude::*, px, rgba, AnyElement, Context, SharedString};
use norma::protocol::ReplyStatus;
use segments::Part;
use ui::i18n::text as t;

mod card;
mod segments;
pub(super) use segments::message_key;

#[derive(Default)]
pub(super) struct State {
    light: Option<bool>,
    expanded: Option<String>,
    #[cfg(target_os = "macos")]
    window: Option<gpui::AnyWindowHandle>,
}

#[cfg(target_os = "macos")]
mod document;
#[cfg(target_os = "macos")]
mod panel;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    workspace: String,
    session: String,
    epoch: u64,
}

impl Scope {
    fn current(app: &MultisoulApp) -> Option<Self> {
        Self::resolve(
            app.desktop_workspace.active_id.as_deref(),
            app.staff.ws.loaded_workspace_id.as_deref(),
            app.staff
                .ws
                .session_meta
                .as_ref()
                .map(|m| (m.desktop_workspace_id.as_str(), m.session_id.as_str())),
            app.staff.ws.workspace_epoch,
        )
    }

    fn resolve(
        active: Option<&str>,
        loaded: Option<&str>,
        meta: Option<(&str, &str)>,
        epoch: u64,
    ) -> Option<Self> {
        let workspace = active?;
        let (owner, session) = meta?;
        if workspace.is_empty() || loaded != active || owner != workspace || session.is_empty() {
            return None;
        }
        Some(Self {
            workspace: workspace.to_owned(),
            session: session.to_owned(),
            epoch,
        })
    }

    fn matches(&self, app: &MultisoulApp) -> bool {
        Self::current(app).as_ref() == Some(self)
    }
}

#[cfg(all(test, target_os = "macos"))]
#[path = "../../../../tests/unit/staff/openui_document.rs"]
mod document_tests;

impl MultisoulApp {
    pub(super) fn staff_text_parts(
        &self,
        text: &str,
        key: String,
        streaming: bool,
        status: ReplyStatus,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = self.staff_theme();
        segments::split(text, status == ReplyStatus::Running)
            .into_iter()
            .enumerate()
            .map(|(i, part)| {
                let id = format!("{key}-{i}");
                match part {
                    Part::Markdown(md) => {
                        let md = if streaming {
                            md.to_owned()
                        } else {
                            crate::preview::rich_link::linkify_inline_paths(md)
                        };
                        div()
                            .w_full()
                            .block()
                            .flex_none()
                            .child(
                                ui::component::text::TextView::markdown(SharedString::from(id), md)
                                    .style(super::appearance::reply_style(theme))
                                    .on_link_click(super::handle_link_click)
                                    .selectable(true)
                                    .h_auto()
                                    .flex_none(),
                            )
                            .into_any_element()
                    }
                    Part::Waiting => div()
                        .text_color(rgba(theme.text_secondary))
                        .text_size(px(13.))
                        .child(t("staff.openui.waiting"))
                        .into_any_element(),
                    Part::Fallback(raw) => {
                        let mut plain = raw.trim().chars().take(1000).collect::<String>();
                        if plain.len() < raw.trim().len() {
                            plain.push('…');
                        }
                        div()
                            .w_full()
                            .flex_none()
                            .p_3()
                            .rounded_lg()
                            .bg(rgba(theme.panel_high))
                            .text_size(px(13.))
                            .text_color(rgba(theme.text_secondary))
                            .child(
                                div()
                                    .text_color(rgba(theme.accent_warm))
                                    .child(t("staff.openui.fallback")),
                            )
                            .child(div().w_full().child(plain))
                            .into_any_element()
                    }
                    Part::View(view) => self.openui_card(view, id, status == ReplyStatus::Done, cx),
                }
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/staff/openui_replay.rs"]
mod replay_tests;
