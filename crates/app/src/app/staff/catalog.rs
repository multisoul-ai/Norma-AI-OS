//! Navigate to real matter surfaces without submitting messages or granting access.
use super::workspace_state::{StaffRightPaneMode, StaffRightTab};
use super::*;
use gpui::{prelude::*, px};
use ui::component::{
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    Icon, Sizable,
};
use ui::i18n::text as t;

impl MultisoulApp {
    pub(super) fn staff_catalog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.weak_entity();
        let has_map = self.staff.ws.chat_wish().is_some() && self.staff.ws.focused_map().is_some();
        let parent = self.current_staff_image_key();
        Button::new("staff-catalog")
            .custom(self.staff_button_style(false, cx))
            .small()
            .h(px(34.))
            .pl(px(1.))
            .gap(px(15.))
            .justify_start()
            .icon(Icon::empty().path("icons/grid.svg"))
            .label(t("staff.matter.catalog"))
            .dropdown_menu(move |mut menu, _, _| {
                for (label, tab, graph) in [
                    ("staff.right.overview", StaffRightTab::KnowledgeMap, false),
                    ("staff.right.tab_decisions", StaffRightTab::Decisions, false),
                    ("staff.matter.files", StaffRightTab::Files, false),
                    ("staff.right.tab_map", StaffRightTab::KnowledgeMap, true),
                    ("staff.right.tab_radar", StaffRightTab::Radar, false),
                ] {
                    if !has_map && tab != StaffRightTab::Radar {
                        continue;
                    }
                    let weak = entity.clone();
                    let key = parent.clone();
                    menu =
                        menu.item(PopupMenuItem::new(t(label)).on_click(move |_, window, cx| {
                            let _ = weak.update(cx, |app, cx| {
                                if app.current_staff_image_key() != key {
                                    return;
                                }
                                app.switch_staff_right_mode(StaffRightPaneMode::Staff, cx);
                                app.staff.matters.preview = None;
                                app.staff.matters.file_preview = None;
                                app.staff.matters.graph = graph;
                                if tab == StaffRightTab::Radar {
                                    app.staff.ws.attached_wish_id = None;
                                    app.staff.ws.show_radar();
                                } else {
                                    app.staff.ws.selected_node_id = None;
                                    app.staff.ws.right_tab = tab;
                                }
                                app.staff.sidebar_open = false;
                                if f32::from(window.viewport_size().width) < 1180. {
                                    app.staff.ws.narrow_drawer_open = true;
                                } else {
                                    app.staff.ws.right_pane_open = true;
                                }
                                cx.notify();
                            });
                        }));
                }
                menu
            })
    }
}

impl MultisoulApp {
    pub(super) fn worker_follow_menu(
        &self,
        map: &norma::protocol::KnowledgeMap,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        use norma::protocol::{MapNodeCategory, NodeActor, NodeStatus};
        if self.staff.ws.chat_wish()?.id != map.wish_id {
            return None;
        }
        let targets: Vec<_> = map
            .nodes
            .iter()
            .filter(|n| {
                n.actor == NodeActor::Ai
                    && n.status != NodeStatus::Excluded
                    && matches!(
                        n.category,
                        MapNodeCategory::Execution
                            | MapNodeCategory::Research
                            | MapNodeCategory::Prototype
                    )
            })
            .map(|n| (n.id.clone(), n.title.clone()))
            .collect();
        if targets.is_empty() {
            return None;
        }
        let owner = self.current_staff_image_key();
        let mid = map.id.clone();
        let entity = cx.weak_entity();
        Some(
            Button::new("worker-follow")
                .custom(self.staff_neutral_style(cx))
                .xsmall()
                .label(t("staff.matter.follow"))
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for (id, title) in targets.clone() {
                        let key = owner.clone();
                        let weak = entity.clone();
                        let map_id = mid.clone();
                        menu = menu.item(PopupMenuItem::new(title).on_click(move |_, _, cx| {
                            let _ = weak.update(cx, |app, cx| {
                                if app.current_staff_image_key() != key
                                    || app.staff.ws.focused_map().is_none_or(|m| {
                                        m.id != map_id || !m.nodes.iter().any(|n| n.id == id)
                                    })
                                {
                                    return;
                                }
                                app.staff.ws.selected_node_id = Some(id.clone());
                                app.staff.matters.graph = false;
                                app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                                cx.notify();
                            });
                        }));
                    }
                    menu
                }),
        )
    }
}
