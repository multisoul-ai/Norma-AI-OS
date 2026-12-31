//! 愿望行操作菜单（支持「我」和 Agent 愿望的删除/恢复及运行中保护）与「已删除」愿望行渲染。

use super::appearance::project_dot_color;
use super::*;
use gpui::{div, prelude::*, px, rgba, svg, Anchor, Div, Focusable, MouseButton, Stateful};
use norma::protocol::{Wish, WishOwner, WishStatus};
use ui::component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    Sizable, StyledExt,
};
use ui::i18n::text as t;
use ui::icons::with_alpha;

/// 返回愿望行菜单按钮的 rest / hover / pressed 视觉 token（跨浅深主题清晰可辨）。
pub(crate) fn wish_menu_trigger_tokens(theme: ui::Theme, focused: bool) -> (u32, u32, u32, u32) {
    let fg = if focused {
        theme.text_secondary
    } else {
        theme.text_tertiary
    };
    let rest_bg = 0x00000000;
    let hover_bg = with_alpha(theme.text_primary, if theme.is_light() { 20 } else { 24 });
    let active_bg = with_alpha(theme.text_primary, if theme.is_light() { 36 } else { 42 });
    (rest_bg, hover_bg, active_bg, fg)
}

impl MultisoulApp {
    pub(super) fn staff_wish_menu_button_style(
        &self,
        focused: bool,
        cx: &gpui::App,
    ) -> ButtonCustomVariant {
        let theme = self.staff_theme();
        let (rest_bg, hover_bg, active_bg, fg) = wish_menu_trigger_tokens(theme, focused);
        ButtonCustomVariant::new(cx)
            .color(rgba(rest_bg).into())
            .foreground(rgba(fg).into())
            .hover(rgba(hover_bg).into())
            .active(rgba(active_bg).into())
    }

    pub(super) fn hand_wish_to_norma(
        &mut self,
        wish_id: String,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(wish) = self
            .staff
            .ws
            .wishes
            .iter()
            .find(|w| {
                w.id == wish_id
                    && w.status != WishStatus::Archived
                    && !self.staff.ws.wish_unavailable(&w.id)
            })
            .cloned()
        else {
            return;
        };
        self.staff.ws.attached_wish_id = Some(wish.id.clone());
        self.staff.ws.show_wish(wish.id, wish.map_id);
        self.staff.ws.narrow_drawer_open = false;
        if let Some(input) = self.staff.input.clone() {
            if input.read(cx).value().trim().is_empty() {
                input.update(cx, |s, cx| s.set_value(wish.title, window, cx));
            }
            input.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// 愿望行右侧 `⋯` 菜单触发器：固定占位、阻止事件冒泡到行选中，右对齐展开避免窄栏溢出。
    pub(super) fn render_wish_row_menu_trigger(
        &self,
        wish: &Wish,
        focused: bool,
        running_protected: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let entity = cx.weak_entity();
        let wish_id = wish.id.clone();
        let status = wish.status;
        let btn_id = format!("staff-wish-menu-{}", wish.id);
        let btn_sel = btn_id.clone();
        let wrap_id = format!("staff-wish-menu-wrap-{}", wish.id);
        let destructive = theme.destructive;
        let accent = theme.accent;
        let secondary = theme.text_secondary;
        let tertiary = theme.text_tertiary;

        div()
            .id(gpui::SharedString::from(wrap_id))
            .flex_none()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                Button::new(gpui::SharedString::from(btn_id))
                    .debug_selector(move || btn_sel.clone())
                    .custom(self.staff_wish_menu_button_style(focused, cx))
                    .xsmall()
                    .w(px(24.))
                    .h(px(24.))
                    .p(px(0.))
                    .rounded(px(6.))
                    .tooltip(t("staff.wishes.row_menu_tip"))
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(14.))
                            .line_height(gpui::relative(1.0))
                            .child("⋯"),
                    )
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        build_wish_row_menu(
                            menu,
                            &entity,
                            WishMenuTarget {
                                wish_id: wish_id.clone(),
                                status,
                                running_protected,
                            },
                            (destructive, accent, secondary, tertiary),
                        )
                    }),
            )
    }

    /// 「已删除」折叠区内的单条已软删除愿望：清晰折行、标注保留推进图，支持行内一键恢复或经行菜单恢复。
    pub(super) fn render_deleted_wish_row(
        &self,
        wish: &Wish,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let projects = self.workspace_projects_summary(cx);
        let (project_tag, dot_col) = wish
            .area_id
            .as_deref()
            .and_then(|id| {
                projects
                    .iter()
                    .enumerate()
                    .find(|(_, p)| p.area_id == id)
                    .map(|(i, p)| (p.name.clone(), Some(project_dot_color(theme, i))))
            })
            .unwrap_or_else(|| (t("staff.wishes.multi_project").to_owned(), None));
        let (owner_bg, owner_fg) = match wish.owner {
            WishOwner::Me => (with_alpha(theme.accent_warm, 24), theme.accent_warm),
            WishOwner::Agent => (with_alpha(theme.accent, 22), theme.accent),
        };
        let row_id = format!("staff-wish-deleted-row-{}", wish.id);
        let row_sel = row_id.clone();
        let restore_id = format!("staff-wish-restore-{}", wish.id);
        let restore_sel = restore_id.clone();
        let wish_id_restore = wish.id.clone();

        div()
            .id(gpui::SharedString::from(row_id))
            .debug_selector(move || row_sel.clone())
            .flex_none()
            .px(px(8.))
            .py(px(7.))
            .rounded(px(10.))
            .bg(rgba(with_alpha(theme.text_primary, 6)))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .items_start()
            .gap(px(8.))
            .child(
                div().mt(px(3.)).flex_none().child(
                    svg()
                        .path("icons/delete.svg")
                        .w(px(13.))
                        .h(px(13.))
                        .text_color(rgba(theme.text_tertiary)),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_start()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_normal()
                                    .text_size(px(12.5))
                                    .line_height(gpui::relative(1.3))
                                    .text_color(rgba(theme.text_secondary))
                                    .line_through()
                                    .child(wish.title.clone()),
                            )
                            .child(self.render_wish_row_menu_trigger(wish, false, false, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(5.))
                            .child(
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(rgba(owner_bg))
                                    .text_size(px(9.5))
                                    .font_semibold()
                                    .text_color(rgba(owner_fg))
                                    .child(if wish.owner == WishOwner::Me {
                                        t("staff.wishes.owner_me")
                                    } else {
                                        t("staff.wishes.owner_agent")
                                    }),
                            )
                            .when_some(dot_col, |r, dot| {
                                r.child(div().size(px(6.)).rounded_full().bg(rgba(dot)))
                            })
                            .child(
                                div()
                                    .max_w(px(74.))
                                    .truncate()
                                    .text_size(px(10.))
                                    .text_color(rgba(theme.text_tertiary))
                                    .child(project_tag),
                            )
                            .when(wish.map_id.is_some(), |r| {
                                r.child(
                                    div()
                                        .px(px(5.5))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(rgba(self.staff_field()))
                                        .text_size(px(9.5))
                                        .text_color(rgba(theme.text_secondary))
                                        .child(t("staff.wishes.map_kept_badge")),
                                )
                            })
                            .child(
                                Button::new(gpui::SharedString::from(restore_id))
                                    .debug_selector(move || restore_sel.clone())
                                    .custom(self.staff_link_style(cx))
                                    .xsmall()
                                    .h(px(20.))
                                    .px(px(5.))
                                    .rounded(px(4.))
                                    .label(t("staff.wishes.restore_action"))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        cx.stop_propagation();
                                        app.user_restore_wish(wish_id_restore.clone(), cx);
                                    })),
                            ),
                    ),
            )
    }
}

struct WishMenuTarget {
    wish_id: String,
    status: WishStatus,
    running_protected: bool,
}

fn build_wish_row_menu(
    menu: PopupMenu,
    app: &gpui::WeakEntity<MultisoulApp>,
    target: WishMenuTarget,
    colors: (u32, u32, u32, u32),
) -> PopupMenu {
    let (destructive, accent, secondary, tertiary) = colors;
    if target.status == WishStatus::Archived {
        let e = app.clone();
        let id = target.wish_id;
        return menu.min_w(px(176.)).item(
            PopupMenuItem::element(move |_, _| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .py(px(2.))
                    .child(
                        svg()
                            .path("icons/refresh.svg")
                            .w(px(13.))
                            .h(px(13.))
                            .text_color(rgba(accent)),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_medium()
                            .text_color(rgba(accent))
                            .child(t("staff.wishes.menu_restore")),
                    )
            })
            .on_click(move |_, _, cx| {
                let _ = e.update(cx, |app, cx| app.user_restore_wish(id.clone(), cx));
            }),
        );
    }

    let done = target.status == WishStatus::Done;
    let toggle_label = if done {
        t("staff.wishes.menu_mark_open")
    } else {
        t("staff.wishes.menu_mark_done")
    };
    let e_owner = app.clone();
    let id_owner = target.wish_id.clone();
    let menu = menu.item(PopupMenuItem::new(t("staff.wishes.switch_owner")).on_click(
        move |_, _, cx| {
            let _ = e_owner.update(cx, |app, cx| {
                if let Some(ws_id) = app.desktop_workspace.active_id.clone() {
                    app.enqueue_wish_op(
                        super::workspace_state::PendingWishOp::ToggleOwner {
                            ws_id,
                            wish_id: id_owner.clone(),
                        },
                        cx,
                    );
                }
            });
        },
    ));
    let e_toggle = app.clone();
    let id_toggle = target.wish_id.clone();
    let mut menu = menu
        .min_w(px(196.))
        .item(PopupMenuItem::new(toggle_label).on_click(move |_, _, cx| {
            let _ = e_toggle.update(cx, |app, cx| {
                app.user_request_toggle_wish(id_toggle.clone(), cx);
            });
        }));

    if !done {
        let e_hand = app.clone();
        let id_hand = target.wish_id.clone();
        menu = menu.item(
            PopupMenuItem::new(t("staff.wishes.hand_to_norma")).on_click(move |_, window, cx| {
                let _ = e_hand.update(cx, |app, cx| {
                    app.hand_wish_to_norma(id_hand.clone(), window, cx);
                });
            }),
        );
    }

    menu = menu.item(PopupMenuItem::separator());

    if target.running_protected {
        menu.item(
            PopupMenuItem::element(move |_, _| {
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .py(px(2.))
                    .child(
                        div().mt(px(2.)).flex_none().child(
                            svg()
                                .path("icons/delete.svg")
                                .w(px(13.))
                                .h(px(13.))
                                .text_color(rgba(tertiary)),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(rgba(tertiary))
                                    .child(t("staff.wishes.menu_delete")),
                            )
                            .child(
                                div()
                                    .whitespace_normal()
                                    .text_size(px(11.))
                                    .text_color(rgba(secondary))
                                    .child(t("staff.wishes.menu_delete_running_hint")),
                            ),
                    )
            })
            .disabled(true),
        )
    } else {
        let e_del = app.clone();
        let id_del = target.wish_id;
        menu.item(
            PopupMenuItem::element(move |_, _| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .py(px(2.))
                    .child(
                        svg()
                            .path("icons/delete.svg")
                            .w(px(13.))
                            .h(px(13.))
                            .text_color(rgba(destructive)),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_medium()
                            .text_color(rgba(destructive))
                            .child(t("staff.wishes.menu_delete")),
                    )
            })
            .on_click(move |_, _, cx| {
                let _ = e_del.update(cx, |app, cx| {
                    app.user_request_delete_wish(id_del.clone(), cx);
                });
            }),
        )
    }
}
