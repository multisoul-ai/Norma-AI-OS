use super::*;
use crate::app::brain_host::{map_worker_host::MapWorkerStartArgs, map_worker_runtime};
use gpui::{div, prelude::*, px, rgba, Div, Window};
use norma::protocol::{KnowledgeMap, MapNode, MessageIntent, NodeStatus};
use ui::component::{
    button::{Button, ButtonVariants},
    input::{Input, InputEvent},
    Disableable, Sizable,
};
use ui::i18n::text as t;

impl MultisoulApp {
    pub(super) fn ensure_map_worker_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(map) = self.staff.ws.focused_map() else {
            return;
        };
        let key = (
            self.desktop_workspace.active_id.clone().unwrap_or_default(),
            map.id.clone(),
            self.staff.ws.selected_node_id.clone().unwrap_or_default(),
        );
        let draft = self
            .staff
            .ws
            .drafts
            .saved
            .children
            .get(&key.1)
            .and_then(|m| m.get(&key.2))
            .cloned();
        let view = &mut self.staff.matters;
        if view.child.as_ref() == Some(&key) && self.staff.ws.map_worker_input.is_some() {
            return;
        }
        let input = view.inputs.entry(key.clone()).or_insert_with(|| {
            let input = cx.new(|cx| {
                InputState::new(window, cx).placeholder(ui::i18n::input_placeholder(
                    "staff.matter.placeholder",
                    window,
                    cx,
                ))
            });
            if let Some(draft) = draft {
                input.update(cx, |s, cx| s.set_value(draft, window, cx));
            }
            cx.subscribe_in(
                &input,
                window,
                |app, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        app.persist_inputs(cx);
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        app.submit_map_worker_input(input, false, window, cx);
                    }
                    cx.notify();
                },
            )
            .detach();
            input
        });
        view.child = Some(key);
        self.staff.ws.map_worker_input = Some(input.clone());
    }

    pub(super) fn follow_up(
        &mut self,
        map: &KnowledgeMap,
        n: &MapNode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.ensure_map_worker_input(window, cx);
        let Some(input) = self.staff.ws.map_worker_input.clone() else {
            return div();
        };
        let actionable = n.actor == norma::protocol::NodeActor::Ai;
        let edit = input.clone();
        let goal = n.question_or_goal.clone();
        let ask = input.clone();
        let disabled = input.read(cx).value().trim().is_empty() || self.staff.matters.saving;
        let label = if n.status == NodeStatus::Done {
            "staff.matter.redo"
        } else if map.execution_approved {
            "staff.matter.submit"
        } else {
            "staff.matter.edit"
        };
        let worker = self.worker_question_button(map, n, &input, disabled, cx);
        let confirm = self.worker_question_confirm(map, n, &input, cx);
        div()
            .flex_none()
            .p(px(12.))
            .gap(px(7.))
            .flex()
            .flex_col()
            .bg(rgba(self.staff_field()))
            .m(px(12.))
            .rounded(px(14.))
            .children(confirm)
            .child(Input::new(&input).small())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .when(actionable && !map.execution_approved, |row| {
                        row.child(
                            Button::new("load-goal")
                                .custom(self.staff_neutral_style(cx))
                                .small()
                                .disabled(!input.read(cx).value().is_empty())
                                .label(t("staff.matter.load_goal"))
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    edit.update(cx, |s, cx| s.set_value(goal.clone(), window, cx));
                                })),
                        )
                    })
                    .child(
                        Button::new("matter-ask")
                            .custom(self.staff_neutral_style(cx))
                            .small()
                            .disabled(disabled)
                            .label(t("staff.matter.ask"))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.submit_map_worker_input(&ask, false, window, cx)
                            })),
                    )
                    .when(actionable, |row| {
                        row.children(worker).child(
                            Button::new("matter-submit")
                                .custom(self.staff_primary_style(cx))
                                .small()
                                .disabled(
                                    disabled
                                        || (map.delivery.blocked.is_some()
                                            && !map.delivery.defects.contains(&n.id)),
                                )
                                .label(t(label))
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.submit_map_worker_input(&input, true, window, cx)
                                })),
                        )
                    }),
            )
    }

    pub(super) fn submit_map_worker_input(
        &mut self,
        input: &Entity<InputState>,
        execute: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = input.read(cx).value().trim().to_string();
        let Some(map) = self.staff.ws.focused_map().cloned() else {
            return;
        };
        let Some(ws) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some((owner, mid, node)) = self.staff.matters.child.clone() else {
            return;
        };
        if text.is_empty()
            || self.staff.matters.saving
            || owner != ws
            || mid != map.id
            || self
                .staff
                .ws
                .selected_node_id
                .as_deref()
                .unwrap_or_default()
                != node
            || self.staff.ws.map_worker_input.as_ref() != Some(input)
        {
            return;
        }
        let n = map.nodes.iter().find(|n| n.id == node);
        if !execute {
            let name = n.map_or(&map.destination_summary, |n| &n.title);
            self.send_workspace_staff_message(
                format!("{} · {name}\n{text}", t("staff.matter.explain")),
                Some(MessageIntent::ExplainNode {
                    map_id: mid,
                    node_id: node,
                    wish_id: map.wish_id,
                }),
                map.area_id,
                cx,
            );
            input.update(cx, |s, cx| s.set_value("", window, cx));
            return;
        }
        let Some(n) = n.filter(|n| n.actor == norma::protocol::NodeActor::Ai) else {
            return;
        };
        if map.execution_approved && brain::acp::worker_scope::WorkerScope::revokes(&text) {
            if let Err(e) = self.user_send_worker_instruction(mid, text, false, cx) {
                self.staff.error = Some(error_message(e));
            } else {
                input.update(cx, |s, cx| s.set_value("", window, cx));
            }
            return;
        }
        let rework = n.status == NodeStatus::Done;
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let target = n.id.clone();
        self.persist_inputs(cx);
        let Some(edit) = self
            .staff
            .ws
            .drafts
            .saved
            .child_id(&mid, &node)
            .map(str::to_owned)
        else {
            return;
        };
        let request = edit.clone();
        let session = self.staff.ws.drafts.saved.session.clone();
        let original = input.read(cx).value().to_string();
        let bg = ws.clone();
        let value = text.clone();
        let input = input.clone();
        self.staff.matters.saving = true;
        let job = cx.background_executor().spawn(async move {
            let updated = store.submit_requirement(&bg, &map, &target, &request, &value, rework)?;
            Ok::<_, brain::knowledge_map::MapError>((
                updated,
                store.list_wishes_versioned(&bg).ok(),
            ))
        });
        cx.spawn_in(window, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, window, cx| {
                app.staff.matters.saving = false;
                if app.desktop_workspace.active_id.as_ref() != Some(&ws)
                    || app.staff.ws.drafts.saved.session != session
                {
                    return;
                }
                match result {
                    Err(e) => app.staff.error = Some(error_message(e.code)),
                    Ok((m, wishes)) => {
                        if let Some(w) = wishes {
                            app.staff.ws.apply_wishes_snapshot(w.wishes, w.version);
                        }
                        if app.staff.ws.drafts.saved.child_id(&mid, &node) == Some(&edit)
                            && input.read(cx).value().as_ref() == original.as_str()
                        {
                            input.update(cx, |s, cx| s.set_value("", window, cx));
                            app.persist_inputs(cx);
                        }
                        if app
                            .staff
                            .ws
                            .maps
                            .get(&mid)
                            .is_none_or(|old| old.revision <= m.revision)
                        {
                            app.staff.ws.maps.insert(mid.clone(), m.clone());
                        }
                        if rework {
                            app.stop_and_release_map_worker(&mid, cx);
                            if app.staff.ws.chat_wish().is_some_and(|w| w.id == m.wish_id)
                                && app.staff.ws.focused_map().is_some_and(|focused| {
                                    focused.id == m.id && focused.revision == m.revision
                                })
                            {
                                app.staff.matters.confirm = Some(m);
                            }
                        } else if m
                            .nodes
                            .iter()
                            .any(|n| n.id == node && n.status == NodeStatus::Running)
                            && map_worker_runtime::active_run_id(&ws, &mid).is_some()
                        {
                            if let Err(err) =
                                app.send_map_worker_instruction(mid, text, false, Some(node), cx)
                            {
                                app.staff.error = Some(error_message(err));
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn confirm_session(
        &self,
        window: &Window,
        map: &KnowledgeMap,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let snapshot = self
            .staff
            .matters
            .confirm
            .as_ref()
            .filter(|m| *m == map)?
            .clone();
        let grant = snapshot.worker_config.as_ref()?.grant.as_ref()?;
        let roots = grant
            .project_roots
            .iter()
            .map(|r| r.display().to_string())
            .collect::<Vec<_>>()
            .join(" · ");
        let scope = if roots.is_empty() {
            t("staff.matter.no_project").to_owned()
        } else {
            roots
        };
        let target = map.delivery.target.as_ref();
        let heading = if let Some(id) = target {
            let node = map.nodes.iter().find(|n| &n.id == id)?;
            format!(
                "{}{}\n{}\n{}",
                t("staff.matter.redo_only"),
                node.title,
                t("staff.matter.keep_review"),
                t("staff.matter.restart")
            )
        } else {
            t("staff.matter.restart").to_owned()
        };
        let data = map
            .nodes
            .iter()
            .filter(|n| n.id != map.destination_id)
            .map(|n| {
                let label = match target {
                    Some(id) if id == &n.id => t("staff.matter.redo_only"),
                    Some(_) => t("staff.matter.retained"),
                    None => "",
                };
                format!(
                    "{label}{} · {} · {}",
                    n.title,
                    n.question_or_goal,
                    n.artifact_refs.join(", ")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let ws = self.desktop_workspace.active_id.clone()?;
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .text_size(px(12.))
                .child(div().whitespace_normal().child(heading))
                .child(
                    div()
                        .id("matter-scope")
                        .max_h(px(
                            (f32::from(window.viewport_size().height) * 0.26).max(92.)
                        ))
                        .line_height(px(18.))
                        .pb(px(6.))
                        .flex_shrink_0()
                        .overflow_y_scroll()
                        .whitespace_normal()
                        .child(
                            [
                                grant.confirmed_goal.clone(),
                                scope,
                                t("staff.map_worker.scoped_notice").to_owned(),
                                data,
                            ]
                            .join("\n"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .child(
                            Button::new("matter-cancel")
                                .custom(self.staff_neutral_style(cx))
                                .small()
                                .label(t("staff.matter.cancel"))
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.staff.matters.confirm = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("matter-confirm")
                                .custom(self.staff_primary_style(cx))
                                .small()
                                .label(t("staff.matter.confirm"))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if app.desktop_workspace.active_id.as_ref() != Some(&ws)
                                        || app.staff.ws.focused_map() != Some(&snapshot)
                                        || app.staff.matters.confirm.take()
                                            != Some(snapshot.clone())
                                    {
                                        return;
                                    }
                                    if let Err(err) = app.start_or_resume_map_worker(
                                        snapshot.id.clone(),
                                        MapWorkerStartArgs {
                                            confirmed: true,
                                            focus_node_id: snapshot.delivery.target.clone(),
                                            ..Default::default()
                                        },
                                        cx,
                                    ) {
                                        app.staff.error = Some(error_message(err));
                                    }
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }
}
