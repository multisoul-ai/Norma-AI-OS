use super::*;
use brain::knowledge_map::draft::{self, Edit};
use gpui::{div, prelude::*, px, rgba, Div, SharedString};
use norma::protocol::{KnowledgeMap, MapNodeCategory, NodeActor};
use ui::component::{
    button::{Button, ButtonVariants},
    input::Input,
    Disableable, Sizable,
};
use ui::i18n::text as t;

pub(super) struct Editor {
    snapshot: KnowledgeMap,
    node: Option<String>,
    title: Entity<InputState>,
    goal: Entity<InputState>,
    dependencies: Vec<String>,
    gate: bool,
    removing: bool,
    error: Option<String>,
}

impl MultisoulApp {
    fn plan_key(&self, map: &KnowledgeMap) -> (String, String) {
        (
            self.desktop_workspace.active_id.clone().unwrap_or_default(),
            map.id.clone(),
        )
    }

    pub(crate) fn editing_plan(&self, map: &KnowledgeMap) -> bool {
        self.staff.matters.editors.contains_key(&self.plan_key(map))
    }

    pub(super) fn plan_actions(
        &self,
        map: &KnowledgeMap,
        selected: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = div().flex_none().flex().flex_wrap().gap(px(6.));
        if map.execution_approved
            || map.host_schedule.is_some()
            || self.staff.ws.chat_wish().is_none()
        {
            return row;
        }
        let choices = if let Some(node) = selected {
            vec![("staff.matter.edit_step", Some(node.to_owned()), false)]
        } else {
            vec![
                ("staff.matter.add_step", None, false),
                ("staff.matter.add_gate", None, true),
                (
                    "staff.matter.edit_end",
                    Some(map.destination_id.clone()),
                    false,
                ),
            ]
        };
        for (key, id, gate) in choices {
            let snapshot = map.clone();
            row = row.child(
                Button::new(key)
                    .custom(self.staff_neutral_style(cx))
                    .xsmall()
                    .label(t(key))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if app.staff.ws.focused_map() != Some(&snapshot) || app.staff.matters.saving
                        {
                            return;
                        }
                        let node = snapshot.nodes.iter().find(|n| Some(&n.id) == id.as_ref());
                        let mut field = |value: &str| {
                            let state = cx.new(|cx| InputState::new(window, cx));
                            state.update(cx, |s, cx| s.set_value(value.to_owned(), window, cx));
                            state
                        };
                        let editor = Editor {
                            snapshot: snapshot.clone(),
                            node: id.clone(),
                            title: field(node.map_or("", |n| &n.title)),
                            goal: field(node.map_or("", |n| {
                                if n.id == snapshot.destination_id {
                                    &snapshot.destination_summary
                                } else {
                                    &n.question_or_goal
                                }
                            })),
                            dependencies: node.map(|n| n.blocked_by.clone()).unwrap_or_default(),
                            gate,
                            removing: false,
                            error: None,
                        };
                        app.staff
                            .matters
                            .editors
                            .insert(app.plan_key(&snapshot), editor);
                        cx.notify();
                    })),
            );
        }
        row
    }

    pub(super) fn plan_editor(&self, map: &KnowledgeMap, cx: &mut Context<Self>) -> Option<Div> {
        let key = self.plan_key(map);
        let editor = self.staff.matters.editors.get(&key)?;
        let busy = self.staff.matters.saving;
        let stale = editor.snapshot != *map;
        let mut panel = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(t(if editor.gate {
                "staff.matter.add_gate"
            } else {
                "staff.matter.step_title"
            }))
            .child(Input::new(&editor.title).small())
            .child(t("staff.matter.criteria"))
            .child(Input::new(&editor.goal).small())
            .child(t("staff.matter.requires"));
        for n in map
            .nodes
            .iter()
            .filter(|n| n.id != map.destination_id && Some(&n.id) != editor.node.as_ref())
        {
            let id = n.id.clone();
            let mark = if editor.dependencies.contains(&id) {
                "☑"
            } else {
                "☐"
            };
            let owner = key.clone();
            panel = panel.child(
                div()
                    .id(SharedString::from(format!("depends-{id}")))
                    .cursor_pointer()
                    .whitespace_normal()
                    .child(format!("{mark}  {}", n.title))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(e) = app.staff.matters.editors.get_mut(&owner) {
                            if e.dependencies.contains(&id) {
                                e.dependencies.retain(|d| d != &id);
                            } else {
                                e.dependencies.push(id.clone());
                            }
                            cx.notify();
                        }
                    })),
            );
        }
        if stale || editor.error.is_some() {
            panel = panel.child(
                div()
                    .text_color(rgba(self.staff_theme().accent_warm))
                    .child(t(if stale {
                        "staff.matter.outdated"
                    } else {
                        "staff.matter.invalid_plan"
                    })),
            );
        }
        let mut actions = div().flex().flex_wrap().gap(px(6.));
        for action in ["save", "cancel", "remove"] {
            if action == "remove"
                && !map.nodes.iter().any(|n| {
                    Some(&n.id) == editor.node.as_ref()
                        && n.actor == NodeActor::Ai
                        && n.category != MapNodeCategory::Destination
                })
            {
                continue;
            }
            let label = match action {
                "save" => "staff.matter.edit",
                "cancel" => "staff.matter.cancel_edit",
                _ if editor.removing => "staff.matter.confirm_remove",
                _ => "staff.matter.remove_step",
            };
            let owner = key.clone();
            actions = actions.child(
                Button::new(action)
                    .custom(if action == "save" {
                        self.staff_primary_style(cx)
                    } else {
                        self.staff_neutral_style(cx)
                    })
                    .small()
                    .disabled(busy || (stale && action != "cancel"))
                    .label(t(label))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.finish_plan_edit(&owner, action, cx);
                    })),
            );
        }
        Some(panel.child(actions))
    }

    fn finish_plan_edit(&mut self, key: &(String, String), action: &str, cx: &mut Context<Self>) {
        if self.staff.matters.saving
            || self
                .staff
                .ws
                .focused_map()
                .is_none_or(|m| self.plan_key(m) != *key)
        {
            return;
        }
        if action == "cancel" {
            self.staff.matters.editors.remove(key);
            cx.notify();
            return;
        }
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let Some(e) = self.staff.matters.editors.get_mut(key) else {
            return;
        };
        let change = if action == "remove" {
            if !e.removing {
                e.removing = true;
                cx.notify();
                return;
            }
            let Some(node) = e.node.clone() else { return };
            Edit::Remove(node)
        } else {
            Edit::Save {
                id: e.node.clone(),
                title: e.title.read(cx).value().to_string(),
                goal: e.goal.read(cx).value().to_string(),
                dependencies: e.dependencies.clone(),
                gate: e.gate,
            }
        };
        let snapshot = e.snapshot.clone();
        let owner = key.clone();
        let ws = key.0.clone();
        self.staff.matters.saving = true;
        let write = cx.background_executor().spawn(async move {
            store.change_delivery(&ws, &snapshot, || true, |m| draft::apply(m, change))
        });
        cx.spawn(async move |app, cx| {
            let result = write.await;
            let _ = app.update(cx, |app, cx| {
                app.staff.matters.saving = false;
                match result {
                    Ok(updated) => {
                        app.staff.matters.editors.remove(&owner);
                        if app.desktop_workspace.active_id.as_ref() == Some(&owner.0)
                            && app
                                .staff
                                .ws
                                .maps
                                .get(&owner.1)
                                .is_some_and(|m| m.revision <= updated.revision)
                        {
                            if action_removed(&updated, app.staff.ws.selected_node_id.as_ref())
                                && app.staff.ws.focused_map().is_some_and(|m| m.id == owner.1)
                            {
                                app.staff.ws.selected_node_id = None;
                            }
                            app.staff.ws.maps.insert(owner.1, updated);
                        }
                    }
                    Err(err) => {
                        if let Some(e) = app.staff.matters.editors.get_mut(&owner) {
                            e.error = Some(err.code);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
fn action_removed(map: &KnowledgeMap, selected: Option<&String>) -> bool {
    selected.is_some_and(|id| map.delivery.retired.contains(id))
}
