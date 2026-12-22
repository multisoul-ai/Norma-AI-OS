use super::segments::{Kind, Status, View};
use super::{MultisoulApp, Scope};
use gpui::{div, prelude::*, px, relative, rgba, AnyElement, Context, SharedString};
use ui::component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::text as t;
use ui::icons::with_alpha;

fn label(status: Status) -> &'static str {
    match status {
        Status::Passed => t("staff.openui.passed"),
        Status::Failed => t("staff.openui.failed"),
        Status::Uncovered => t("staff.openui.uncovered"),
        Status::Preferred => t("staff.openui.preferred"),
        Status::Alternative => t("staff.openui.alternative"),
        Status::Deferred => t("staff.openui.deferred"),
        Status::Done => t("staff.openui.done"),
        Status::Active => t("staff.openui.active"),
        Status::Pending => t("staff.openui.pending"),
    }
}

impl View {
    fn heading(&self) -> &'static str {
        match self.kind {
            Kind::Report => t("staff.openui.report"),
            Kind::Comparison => t("staff.openui.comparison"),
            Kind::Progress => t("staff.openui.progress"),
        }
    }

    fn summary(&self) -> String {
        if self.rows.is_empty() {
            return match self.kind {
                Kind::Report => t("staff.openui.empty"),
                Kind::Comparison => t("staff.openui.empty_comparison"),
                Kind::Progress => t("staff.openui.empty_progress"),
            }
            .into();
        }
        self.kind
            .statuses()
            .iter()
            .map(|s| {
                let count = self.rows.iter().filter(|row| row.status == *s).count();
                format!("{} {count}", label(*s))
            })
            .collect::<Vec<_>>()
            .join("   ·   ")
    }

    fn details(&self) -> String {
        self.rows
            .iter()
            .map(|row| {
                let mut line = format!("{}  ·  {}", label(row.status), row.label);
                if !row.detail.is_empty() {
                    line.push('\n');
                    line.push_str(&row.detail);
                }
                line
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

impl MultisoulApp {
    pub(super) fn openui_card(
        &self,
        view: View,
        id: String,
        done: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = &self.staff.ws.openui;
        let light = state.light.unwrap_or(self.theme.is_light());
        let theme = if light {
            super::super::appearance::derive_staff_theme(ui::Theme::for_id(ui::ThemeId::PaperBlue))
        } else {
            self.staff_theme()
        };
        let scope = Scope::current(self);
        let can_open = cfg!(target_os = "macos") && scope.is_some() && done;
        let expanded = state.expanded.as_ref() == Some(&id);
        let show = !can_open || expanded;
        let button = |suffix: &str, title: &'static str, primary: bool| {
            let color = if primary {
                theme.accent_cyan
            } else {
                theme.text_primary
            };
            Button::new(SharedString::from(format!("{id}-{suffix}")))
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(rgba(color).into())
                        .color(rgba(with_alpha(color, if primary { 26 } else { 0 })).into())
                        .hover(rgba(with_alpha(color, 42)).into())
                        .active(rgba(with_alpha(color, 60)).into()),
                )
                .small()
                .rounded(px(7.))
                .label(title)
        };
        let summary = view.summary();
        let mut card = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(7.))
            .p(px(13.))
            .rounded(px(12.))
            .border_1()
            .border_color(rgba(with_alpha(theme.text_primary, 26)))
            .bg(rgba(theme.panel_high))
            .text_color(rgba(theme.text_primary))
            .text_size(px(13.))
            .line_height(relative(1.45))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgba(theme.text_secondary))
                    .child(format!("{}  ·  {}", view.heading(), t("staff.openui.demo"))),
            )
            .child(
                div()
                    .w_full()
                    .font_medium()
                    .text_size(px(15.))
                    .child(view.title.clone()),
            )
            .child(
                div()
                    .w_full()
                    .text_color(rgba(theme.text_secondary))
                    .child(summary.clone()),
            );
        let mut actions = div().flex().flex_wrap().items_center().gap(px(5.));
        let theme_button = button(
            "theme",
            if light {
                t("staff.openui.dark")
            } else {
                t("staff.openui.light")
            },
            false,
        );
        let text_button = button(
            "details",
            if expanded {
                t("staff.openui.collapse")
            } else {
                t("staff.openui.expand")
            },
            false,
        );
        #[cfg(target_os = "macos")]
        if let Some(scope) = scope.filter(|_| can_open) {
            let fallback = format!(
                "{}  ·  {}\n{}\n{}\n\n{}",
                view.heading(),
                t("staff.openui.demo"),
                view.title,
                summary,
                view.details()
            );
            let payload =
                serde_json::to_string(&view).expect("validated view contains only text and enums");
            let open = button("panel", t("staff.openui.open"), true);
            let target = id.clone();
            actions = actions.child(open.on_click(cx.listener(move |app, _, window, cx| {
                if !scope.matches(app) {
                    return;
                }
                match super::panel::open(
                    &payload,
                    fallback.clone(),
                    light,
                    scope.clone(),
                    window,
                    cx,
                ) {
                    Ok(next) => {
                        if let Some(old) = app.staff.ws.openui.window.replace(next) {
                            let _ = old.update(cx, |_, window, _| window.remove_window());
                        }
                    }
                    Err(_) => {
                        app.staff.ws.openui.expanded = Some(target.clone());
                        app.staff.ws.list_state.remeasure();
                        app.show_staff_toast(
                            ui::i18n::message("staff.openui.unavailable", &[]),
                            None,
                            cx,
                        );
                        cx.notify();
                    }
                }
            })));
        }
        if can_open && !view.rows.is_empty() {
            actions = actions.child(text_button.on_click(cx.listener(move |app, _, _, cx| {
                app.staff.ws.openui.expanded = (!expanded).then(|| id.clone());
                app.staff.ws.list_state.remeasure();
                cx.notify();
            })));
        }
        actions = actions.child(theme_button.on_click(cx.listener(move |app, _, _, cx| {
            app.staff.ws.openui.light = Some(!light);
            cx.notify();
        })));
        if show && !view.rows.is_empty() {
            card = card.child(div().w_full().child(view.details()));
        }
        card.child(actions).into_any_element()
    }
}
