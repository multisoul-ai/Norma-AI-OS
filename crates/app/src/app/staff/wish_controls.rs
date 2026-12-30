//! 愿望清单快速创建控件（我 / Agent 归属切换、多项目下拉选择器与筛选胶囊）。

use super::workspace_state::WishFilter;
use super::*;
use gpui::{div, prelude::*, px, rgba, Div};
use norma::protocol::WishOwner;
use ui::component::{
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    Sizable,
};
use ui::i18n::text as t;

impl MultisoulApp {
    pub(super) fn wish_draft_controls(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.staff_theme();
        let owner = self.staff.ws.wish_draft_owner;
        let current_area = self.staff.ws.wish_draft_area_id.clone();
        let areas = self.desktop_workspace.areas.clone();
        let area_label = current_area
            .as_deref()
            .and_then(|id| areas.iter().find(|a| a.id == id))
            .map(|a| a.display_name.clone())
            .unwrap_or_else(|| t("staff.wishes.multi_project").to_owned());
        let entity = cx.weak_entity();
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                Button::new("staff-wish-owner-toggle")
                    .debug_selector(|| "staff-wish-owner-toggle".into())
                    .custom(self.staff_button_style(owner == WishOwner::Agent, cx))
                    .xsmall()
                    .h(px(24.))
                    .px(px(8.))
                    .rounded_full()
                    .label(if owner == WishOwner::Me {
                        t("staff.wishes.owner_me")
                    } else {
                        t("staff.wishes.owner_agent")
                    })
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.staff.ws.wish_draft_owner = match app.staff.ws.wish_draft_owner {
                            WishOwner::Me => WishOwner::Agent,
                            WishOwner::Agent => WishOwner::Me,
                        };
                        cx.notify();
                    })),
            )
            .child(
                Button::new("staff-wish-project-picker")
                    .debug_selector(|| "staff-wish-project-picker".into())
                    .custom(self.staff_button_style(false, cx))
                    .xsmall()
                    .h(px(24.))
                    .max_w(px(108.))
                    .px(px(7.))
                    .rounded_full()
                    .child(
                        div()
                            .max_w(px(76.))
                            .truncate()
                            .text_size(px(11.))
                            .text_color(rgba(theme.text_secondary))
                            .child(area_label),
                    )
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu, _, _| {
                        let e_all = entity.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t("staff.wishes.multi_project"))
                                .checked(current_area.is_none())
                                .on_click(move |_, _, cx| {
                                    let _ = e_all.update(cx, |app, cx| {
                                        app.staff.ws.wish_draft_area_id = None;
                                        cx.notify();
                                    });
                                }),
                        );
                        for area in &areas {
                            let id = area.id.clone();
                            let e = entity.clone();
                            menu = menu.item(
                                PopupMenuItem::new(area.display_name.clone())
                                    .checked(current_area.as_deref() == Some(id.as_str()))
                                    .on_click(move |_, _, cx| {
                                        let _ = e.update(cx, |app, cx| {
                                            app.staff.ws.wish_draft_area_id = Some(id.clone());
                                            cx.notify();
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            )
    }

    pub(super) fn wish_project_filter(&self, area: &str, cx: &mut Context<Self>) -> Div {
        let name = self
            .desktop_workspace
            .areas
            .iter()
            .find(|a| a.id == area)
            .map(|a| a.display_name.as_str())
            .unwrap_or(area);
        div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(6.))
            .rounded(px(8.))
            .bg(rgba(self.staff_selected_bg()))
            .text_color(rgba(self.staff_theme().accent))
            .text_size(px(11.))
            .child(div().flex_1().min_w_0().truncate().child(ui::i18n::format(
                "staff.wishes.lens",
                &[("name", name.to_owned())],
            )))
            .child(
                Button::new("staff-wish-clear-lens")
                    .custom(self.staff_link_style(cx))
                    .xsmall()
                    .icon(ui::component::IconName::Close)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.staff.ws.project_pulse_filter = None;
                        cx.notify();
                    })),
            )
    }

    pub(super) fn wish_filter_chips(&self, cx: &mut Context<Self>) -> Div {
        self.filter_row(
            self.staff.ws.wish_filter,
            [
                (
                    WishFilter::All,
                    "staff-wish-filter-all",
                    "staff.wishes.filter_all",
                ),
                (
                    WishFilter::Me,
                    "staff-wish-filter-me",
                    "staff.wishes.filter_me",
                ),
                (
                    WishFilter::Agent,
                    "staff-wish-filter-agent",
                    "staff.wishes.filter_agent",
                ),
            ],
            false,
            |app, kind| app.staff.ws.wish_filter = kind,
            cx,
        )
    }
    pub(super) fn status_filter_chips(&self, cx: &mut Context<Self>) -> Div {
        self.filter_row(
            self.staff.ws.status_filter,
            [
                (None, "staff-status-all", "staff.wishes.filter_all"),
                (Some(0), "staff-status-attention", "staff.matter.attention"),
                (Some(1), "staff-status-working", "staff.matter.working"),
            ],
            true,
            |app, kind| app.staff.ws.status_filter = kind,
            cx,
        )
    }
    fn filter_row<T: Copy + Eq + 'static>(
        &self,
        current: T,
        items: [(T, &'static str, &'static str); 3],
        stretch: bool,
        select: fn(&mut Self, T),
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.staff_theme();
        let mut row = div()
            .min_w_0()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(2.));
        for (kind, id, key) in items {
            let selected = current == kind;
            row = row.child(
                Button::new(id)
                    .debug_selector(move || id.to_owned())
                    .custom(if selected {
                        self.staff_button_style(true, cx)
                    } else {
                        self.staff_neutral_style(cx)
                    })
                    .border_1()
                    .border_color(rgba(if selected {
                        self.staff_selected_line()
                    } else {
                        0x00000000
                    }))
                    .xsmall()
                    .h(px(24.))
                    .when(stretch, |b| b.flex_1())
                    .px(px(3.))
                    .rounded_full()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgba(if selected {
                                theme.accent
                            } else {
                                theme.text_secondary
                            }))
                            .child(t(key)),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        select(app, kind);
                        cx.notify();
                    })),
            );
        }
        row
    }
}
