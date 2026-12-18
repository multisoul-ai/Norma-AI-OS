//! Workspace task navigation; execution always stays on the owning project entity.
use super::*;
#[cfg(test)]
#[path = "../../../tests/unit/staff_workspace_tests.rs"]
mod tests;
use gpui::{div, prelude::*, px, rgba, Div, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    Disableable, Sizable,
};
use ui::i18n::text as t;

impl crate::workspace::desktop::DesktopWorkspaceUiState {
    pub(in crate::app) fn staff_projects(
        &self,
    ) -> impl Iterator<Item = (&storage::DesktopProjectArea, &Entity<MultisoulApp>)> {
        self.areas.iter().filter_map(|area| {
            let workspace = self.active_id.as_ref()?;
            if &area.desktop_workspace_id != workspace || self.area_errors.contains_key(&area.id) {
                return None;
            }
            let project = self.sessions.get(&(workspace.clone(), area.id.clone()))?;
            Some((area, project))
        })
    }
}

impl MultisoulApp {
    pub(in crate::app) fn staff_area_ready(&self, area: &storage::DesktopProjectArea) -> bool {
        self.workspace_id.is_some()
            && self.workspace_route_id.is_some()
            && self.runtime.workspace_root() == Some(area.root.as_path())
    }

    pub(super) fn sync_staff_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.staff.workspace_id != self.desktop_workspace.active_id {
            self.staff.workspace_id = self.desktop_workspace.active_id.clone();
            self.staff.selected = None;
            self.staff.project_filter = None;
            self.staff.target_project = None;
            self.staff.query.clear();
            self.staff.archive_view = false;
            self.staff.toast = None;
            if let Some(search) = &self.staff.search {
                search.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        self.staff.tasks.clear();
        self.staff.task_projects.clear();
        self.staff.available_projects.clear();
        self.staff.busy = false;
        let desktop = &self.desktop_workspace;
        let Some(workspace) = desktop.active_id.as_ref() else {
            return;
        };
        for (area, project) in desktop.staff_projects() {
            if !project.read(cx).staff_area_ready(area) {
                continue;
            }
            self.staff
                .available_projects
                .push((area.id.clone(), area.display_name.clone()));
            let tasks = project.update(cx, |project, cx| {
                project.load_staff_tasks(cx);
                project.staff.tasks.values().cloned().collect::<Vec<_>>()
            });
            self.staff.busy |= project.read(cx).staff.busy;
            for task in tasks {
                if task
                    .read_desktop_id
                    .as_ref()
                    .is_some_and(|id| id != workspace)
                {
                    continue;
                }
                self.staff.task_projects.insert(
                    task.id.clone(),
                    (area.id.clone(), area.display_name.clone()),
                );
                self.staff.tasks.insert(task.id.clone(), task);
            }
        }
        for selection in [
            &mut self.staff.target_project,
            &mut self.staff.project_filter,
        ] {
            if selection.as_ref().is_some_and(|id| {
                !self
                    .staff
                    .available_projects
                    .iter()
                    .any(|(area, _)| area == id)
            }) {
                *selection = None;
            }
        }
        if self
            .staff
            .selected
            .as_ref()
            .is_some_and(|id| !self.staff.tasks.contains_key(id))
        {
            self.staff.selected = None;
        }
    }

    pub(crate) fn staff_area_id(&self) -> Option<&str> {
        if let Some(id) = &self.staff.selected {
            return self
                .staff
                .task_projects
                .get(id)
                .map(|(area, _)| area.as_str());
        }
        let desktop = &self.desktop_workspace;
        self.staff.target_project.as_deref().or_else(|| {
            let preferred = self
                .staff
                .project_filter
                .as_ref()
                .or(desktop.expanded_area_id.as_ref());
            self.staff
                .available_projects
                .iter()
                .min_by_key(|(area, _)| Some(area) != preferred)
                .map(|(area, _)| area.as_str())
        })
    }

    pub(crate) fn staff_project(&self) -> Option<Entity<Self>> {
        self.staff_project_for_area(self.staff_area_id()?)
    }

    pub(super) fn staff_project_for_area(&self, id: &str) -> Option<Entity<Self>> {
        let workspace = self.desktop_workspace.active_id.as_ref()?;
        self.desktop_workspace
            .sessions
            .get(&(workspace.clone(), id.to_owned()))
            .cloned()
    }

    pub(super) fn select_staff_workspace_task(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.staff.busy {
            return;
        }
        self.stash_staff_images(id.clone());
        self.staff.target_project = None;
        self.staff.sidebar_open = false;
        self.staff.selected = id.clone();
        if let Some(project) = self.staff_project() {
            project.update(cx, |project, cx| project.select_staff_task(id, window, cx));
        }
        cx.notify();
    }

    fn select_staff_target(
        &mut self,
        area: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.staff.busy
            || self.staff.selected.is_some()
            || area.as_ref().is_some_and(|id| {
                !self
                    .staff
                    .available_projects
                    .iter()
                    .any(|(area, _)| area == id)
            })
        {
            return;
        }
        self.staff.target_project = area;
        if let Some(project) = self.staff_project() {
            project.update(cx, |project, cx| {
                project.select_staff_task(None, window, cx)
            });
        }
        cx.notify();
    }

    pub(super) fn select_staff_project(
        &mut self,
        area: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.staff.busy {
            return;
        }
        self.staff.project_filter = area.clone();
        if let Some(area) = area {
            let selected = self
                .staff
                .task_projects
                .iter()
                .find(|(_, (owner, _))| *owner == area)
                .map(|(id, _)| id.clone());
            self.select_staff_workspace_task(selected, window, cx);
        }
        cx.notify();
    }

    pub(super) fn staff_project_picker(
        &self,
        target: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let current = if target {
            self.staff.target_project.clone()
        } else {
            self.staff.project_filter.clone()
        };
        let areas = self.staff.available_projects.clone();
        let all = t(if target {
            "staff.workspace_projects"
        } else {
            "workspace.all_projects"
        });
        let label = areas
            .iter()
            .find(|(id, _)| Some(id) == current.as_ref())
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| all.to_owned());
        let entity = cx.weak_entity();
        Button::new(if target {
            "staff-target-project"
        } else {
            "staff-project-filter"
        })
        .debug_selector(move || {
            if target {
                "staff-target-project".into()
            } else {
                "staff-project-filter".into()
            }
        })
        .custom(self.staff_button_style(false, cx))
        .small()
        .when(target, |button| button.h(px(36.)).rounded(px(8.)))
        .when(!target, |button| {
            button.h(px(32.)).rounded_full().max_w(px(120.))
        })
        .child(
            div()
                .max_w(px(if target { 220. } else { 80. }))
                .truncate()
                .text_size(px(13.))
                .child(label),
        )
        .dropdown_caret(true)
        .disabled(areas.is_empty() || self.staff.busy)
        .dropdown_menu(move |mut menu, _, _| {
            for (id, label) in std::iter::once((None, all.to_owned())).chain(
                areas
                    .iter()
                    .map(|(id, name)| (Some(id.clone()), name.clone())),
            ) {
                let entity = entity.clone();
                menu = menu.item(
                    PopupMenuItem::element(move |_, _| {
                        div().max_w(px(400.)).truncate().child(label.clone())
                    })
                    .checked(current == id)
                    .on_click(move |_, window, cx| {
                        let _ = entity.update(cx, |app, cx| {
                            if target {
                                app.select_staff_target(id.clone(), window, cx);
                            } else {
                                app.select_staff_project(id.clone(), window, cx);
                            }
                        });
                    }),
                );
            }
            menu.max_h(px(360.)).scrollable(true)
        })
        .into_any_element()
    }

    pub(crate) fn staff_workspace_picker(
        &self,
        max_width: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let current = self.desktop_workspace.active_id.clone();
        let workspaces = self.desktop_workspace.workspaces.clone();
        let label = self
            .desktop_workspace
            .active()
            .map(|w| w.name.clone())
            .unwrap_or_default();
        let entity = cx.weak_entity();
        Button::new("staff-workspace-picker")
            .custom(self.staff_button_style(false, cx))
            .small()
            .h(px(30.))
            .max_w(px(max_width))
            .rounded(px(8.))
            .child(
                div()
                    .max_w(px((max_width - 40.).max(24.)))
                    .truncate()
                    .text_size(px(12.))
                    .child(label),
            )
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for workspace in &workspaces {
                    let id = workspace.id.clone();
                    let entity = entity.clone();
                    menu = menu.item(
                        PopupMenuItem::new(workspace.name.clone())
                            .checked(current.as_ref() == Some(&id))
                            .on_click(move |_, window, cx| {
                                let _ = entity.update(cx, |app, cx| {
                                    app.open_desktop_workspace(id.clone(), window, cx)
                                });
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    pub(super) fn staff_conversation_area(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let target = self
            .staff_area_id()
            .and_then(|id| {
                self.staff
                    .available_projects
                    .iter()
                    .find(|(area, _)| area == id)
            })
            .map(|(_, name)| name.clone())
            .unwrap_or_default();
        let mut center = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .rounded(px(20.))
            .bg(rgba(self.staff_theme().panel));
        if self.staff.selected.is_none() && !target.is_empty() {
            center = center.child(
                div()
                    .px(px(28.))
                    .pt(px(16.))
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .items_center()
                    .child(div().text_size(px(12.)).child(t("staff.view_scope")))
                    .child(self.staff_project_picker(true, cx))
                    .when(self.staff.target_project.is_none(), |row| {
                        row.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgba(self.staff_theme().text_secondary))
                                .child(format!("{} · {}", t("staff.new_task_project"), target)),
                        )
                    }),
            );
        }
        if let Some(project) = self.staff_project() {
            center.child(project.update(cx, |app, cx| {
                if app.staff.selected != self.staff.selected {
                    app.select_staff_task(self.staff.selected.clone(), window, cx);
                }
                app.render_staff_conversation(&target, window, cx)
            }))
        } else {
            center.child(div().p_6().child(
                if !self.desktop_workspace.areas.iter().any(|area| {
                    Some(&area.desktop_workspace_id) == self.desktop_workspace.active_id.as_ref()
                }) {
                    t("staff.no_projects")
                } else {
                    t("staff.projects_loading")
                },
            ))
        }
    }
}
