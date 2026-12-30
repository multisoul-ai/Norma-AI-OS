use super::*;
use gpui::{div, prelude::*, px, rgba, Div, ListAlignment, ListState, Stateful, Window};
use norma::protocol::{
    KnowledgeMap, MapNode, MapNodeCategory, MapWorkerStatus, NodeActor, NodeStatus, Wish,
    WishStatus,
};
use ui::component::{
    button::{Button, ButtonVariants},
    Sizable, StyledExt,
};
use ui::i18n::text as t;
use workspace_state::WorkspaceStaffState;

#[derive(Default)]
pub(crate) struct MatterViews {
    pub(super) editors: BTreeMap<(String, String), super::plan_editor::Editor>,
    pub graph: bool,
    pub confirm: Option<KnowledgeMap>,
    pub visible: Vec<usize>,
    pub list: Option<ListState>,
    pub(super) parent: Option<StaffImageDraftKey>,
    parents: BTreeMap<StaffImageDraftKey, (String, ListState, Option<String>, Vec<usize>)>,
    pub child: Option<(String, String, String)>,
    pub inputs: BTreeMap<(String, String, String), Entity<InputState>>,
    pub expanded: bool,
    pub preview: Option<(u64, String)>,
    pub saving: bool,
}

impl WorkspaceStaffState {
    // The default map is a preview. Unassigned workspace turns have no implicit recipient.
    pub fn chat_wish(&self) -> Option<&Wish> {
        self.focused_wish_id.as_ref()?;
        self.focused_wish()
    }

    pub fn has_workspace_history(&self) -> bool {
        self.messages
            .iter()
            .any(|m| m.intent.as_ref().and_then(|i| i.wish_id()).is_none())
    }

    pub(super) fn matter_group(&self, w: &Wish) -> usize {
        let Some(m) = w
            .map_id
            .as_ref()
            .and_then(|id| self.maps.get(id))
            .filter(|m| m.wish_id == w.id)
        else {
            return 2;
        };
        let run = self.map_worker_runs.get(&m.id);
        if !m.execution_approved
            || m.delivery.blocked.is_some()
            || m.nodes.iter().any(|n| {
                matches!(n.status, NodeStatus::Failed | NodeStatus::WaitingHitl)
                    || n.pending_question_id.is_some()
                    || n.pending_proposal_id.is_some()
            })
            || run.is_some_and(|r| {
                matches!(
                    r.status,
                    MapWorkerStatus::WaitingQuestion
                        | MapWorkerStatus::WaitingPermission
                        | MapWorkerStatus::Failed
                        | MapWorkerStatus::PausedHitl
                )
            })
        {
            return 0;
        }
        if self.wish_has_map_work(w) {
            1
        } else {
            2
        }
    }
}

impl MultisoulApp {
    pub(super) fn sync_matter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.current_staff_image_key();
        let view = &mut self.staff.matters;
        let ws = &mut self.staff.ws;
        if key != view.parent {
            let first_workspace = view.parent.is_none() && ws.chat_wish().is_none();
            if let Some(old) = view.parent.take() {
                let draft = self
                    .staff
                    .input
                    .as_ref()
                    .map(|i| i.read(cx).value().to_string())
                    .unwrap_or_default();
                if let Some(list) = view.list.take() {
                    view.parents.insert(
                        old,
                        (
                            draft,
                            list,
                            ws.composer_target_area_id.take(),
                            std::mem::take(&mut view.visible),
                        ),
                    );
                }
            }
            let (draft, list, area, visible) = key
                .as_ref()
                .and_then(|k| view.parents.remove(k))
                .unwrap_or_else(|| {
                    (
                        key.as_ref()
                            .and_then(|k| ws.drafts.saved.parents.get(&k.task))
                            .cloned()
                            .unwrap_or_default(),
                        ListState::new(0, ListAlignment::Bottom, px(600.)),
                        None,
                        Vec::new(),
                    )
                });
            if let Some(input) = &self.staff.input {
                if !first_workspace || input.read(cx).value().is_empty() {
                    input.update(cx, |s, cx| s.set_value(draft, window, cx));
                }
            }
            ws.composer_target_area_id = area;
            view.visible = visible;
            if let Some(owner) = key.clone() {
                let app = cx.weak_entity();
                list.set_scroll_handler(move |event, _, cx| {
                    let first = event.visible_range.start;
                    let tail = event.is_following_tail || event.visible_range.end >= event.count;
                    let _ = app.update(cx, |app, cx| {
                        let view = &app.staff.matters;
                        if view.parent.as_ref() != Some(&owner) {
                            return;
                        }
                        let ws = &mut app.staff.ws;
                        let reading = &mut ws.drafts.saved.reading;
                        let changed = if tail {
                            reading.remove(&owner.task).is_some()
                        } else if let Some(row) =
                            view.visible.get(first).and_then(|ix| ws.messages.get(*ix))
                        {
                            reading.insert(owner.task.clone(), row.seq) != Some(row.seq)
                        } else {
                            false
                        };
                        if changed {
                            app.persist_inputs(cx);
                        }
                    });
                });
            }
            view.list = Some(list);
            view.parent = key;
            view.expanded = false;
            view.preview = None;
            view.confirm = None;
            view.child = None;
            view.graph = ws.chat_wish().is_none() && ws.focused_map().is_some();
            ws.map_worker_input = None;
            ws.message_view = None;
        }
        let w = ws.chat_wish();
        let parent = w.map(|w| w.id.as_str());
        let collapsed = !view.expanded
            && (w.is_some_and(|w| w.status == WishStatus::Done)
                || ws.focused_map().is_some_and(|m| {
                    Some(m.wish_id.as_str()) == parent && m.delivery.target.is_some()
                }));
        let end = ws
            .focused_map()
            .and_then(|m| m.delivery.versions.last().map(|_| m.updated_at_ms));
        let mut visible: Vec<_> = ws
            .messages
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.intent.as_ref().and_then(|i| i.wish_id()) == parent
                    && (!collapsed || end.is_none_or(|ms| r.at_ms > ms))
            })
            .map(|(i, _)| i)
            .collect();
        if ws.streaming_reply.is_some() && ws.active_turn_wish_id.as_deref() == parent {
            visible.push(ws.messages.len());
        }
        let list = view
            .list
            .get_or_insert_with(|| ListState::new(0, ListAlignment::Bottom, px(600.)));
        let count = list.item_count();
        if view.visible != visible || count != visible.len() {
            list.splice(0..count, visible.len());
            list.scroll_to(gpui::ListOffset {
                item_ix: view
                    .parent
                    .as_ref()
                    .and_then(|k| ws.drafts.saved.reading.get(&k.task))
                    .and_then(|seq| {
                        visible
                            .iter()
                            .position(|i| ws.messages.get(*i).is_some_and(|r| r.seq == *seq))
                    })
                    .unwrap_or(visible.len()),
                offset_in_item: px(0.),
            });
        } else if count > 0 && visible.last() == Some(&ws.messages.len()) {
            list.splice(count - 1..count, 1);
        }
        view.visible = visible;
    }

    pub(super) fn matter_heading(&self, cx: &mut Context<Self>) -> Option<Div> {
        let wish = self.staff.ws.chat_wish()?;
        let theme = self.staff_theme();
        let mut head = div().px(px(22.)).flex().flex_col().gap(px(8.));
        if let Some(m) = self.staff.ws.focused_map() {
            if let Some(last) = m.delivery.versions.last() {
                let open = self.staff.matters.expanded;
                let mut summary = div()
                    .id("matter-final")
                    .overflow_y_scroll()
                    .max_h(px(if open { 238. } else { 192. }))
                    .text_size(px(14.))
                    .whitespace_normal()
                    .child(div().font_semibold().pb(px(6.)).child("Norma"))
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
                                .child(format!("#{} · {}", version.revision, version.report)),
                        );
                    }
                    for (idx, (path, contents)) in version.files.iter().enumerate() {
                        let key = (version.revision, path.clone());
                        let show = self.staff.matters.preview.as_ref() == Some(&key);
                        summary =
                            summary.child(
                                div().pt(px(6.)).flex().child(
                                    Button::new(gpui::SharedString::from(format!(
                                        "delivery-file-{}-{idx}",
                                        version.revision
                                    )))
                                    .custom(self.staff_neutral_style(cx))
                                    .small()
                                    .label(path.clone())
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.staff.matters.preview = (!show).then(|| key.clone());
                                        cx.notify();
                                    })),
                                ),
                            );
                        if show {
                            summary = summary
                                .child(div().p(px(8.)).text_size(px(12.)).child(contents.clone()));
                        }
                    }
                }
                if wish.status == WishStatus::Done && !open {
                    summary = summary.pb(px(6.));
                }
                head = head
                    .py(px(12.))
                    .text_color(rgba(theme.text_primary))
                    .items_start()
                    .child(
                        Button::new("matter-history")
                            .custom(self.staff_neutral_style(cx))
                            .xsmall()
                            .label(t(if open {
                                "staff.matter.fold"
                            } else {
                                "staff.matter.history"
                            }))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.staff.matters.expanded = !app.staff.matters.expanded;
                                cx.notify();
                            })),
                    )
                    .child(summary.w_full());
            }
        }
        Some(head)
    }

    pub(super) fn render_matter(
        &mut self,
        files: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.staff_theme();
        let mut body = div()
            .id("matter-overview")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col();
        let Some(map) = self.display_worker_map() else {
            return body.child(div().p(px(16.)).child(t("staff.matter.empty")));
        };
        let selected = self.staff.ws.selected_node(&map);
        let mut list = div()
            .id("matter-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(px(13.))
            .text_color(rgba(theme.text_primary));
        if files {
            let mut count = 0;
            for n in &map.nodes {
                if selected.is_some_and(|s| s.id != n.id) {
                    continue;
                }
                for path in &n.artifact_refs {
                    count += 1;
                    list = list.child(
                        div()
                            .flex_none()
                            .whitespace_normal()
                            .child(format!("{} · {}", n.title, path)),
                    );
                }
            }
            if count == 0 {
                list = list.child(t("staff.matter.empty"));
            }
            return body.child(list);
        }
        body = body.child(self.render_map_worker_bar(&map, window, cx));
        if let Some(reason) = &map.delivery.blocked {
            list = list.child(
                div()
                    .text_color(rgba(theme.accent_warm))
                    .child(reason.clone()),
            );
        }
        let rounds = map.delivery.rounds.len()
            + map
                .host_schedule
                .as_ref()
                .map_or(0, brain::knowledge_map::hosted::quality_rounds);
        if rounds > 0 {
            list = list.child(format!("{} {rounds}/2", t("staff.matter.correction")));
        }
        if let Some(editor) = self.plan_editor(&map, cx) {
            return body.child(list.child(editor));
        }
        if !map.execution_approved && selected.is_none_or(|n| n.category != MapNodeCategory::Fog) {
            list = list.child(self.plan_actions(&map, selected.map(|n| n.id.as_str()), cx));
        }
        if let Some(n) = selected {
            list = list.child(self.render_map_node_detail(&map, n, cx));
            for r in map.delivery.changes.iter().filter(|r| r.node == n.id) {
                list = list.child(div().flex_none().whitespace_normal().child(format!(
                    "{} · {} → {}",
                    t(if r.received.is_some() {
                        "staff.matter.received"
                    } else {
                        "staff.matter.saved"
                    }),
                    r.before,
                    r.after
                )));
            }
            body = body.child(list);
            if n.actor == norma::protocol::NodeActor::Ai
                && !matches!(
                    n.category,
                    MapNodeCategory::Destination | MapNodeCategory::Fog
                )
            {
                body = body.child(self.follow_up(&map, n, window, cx));
            }
            return body;
        }
        list = list.child(
            Button::new("matter-map")
                .custom(self.staff_neutral_style(cx))
                .small()
                .label(t("staff.right.tab_map"))
                .on_click(cx.listener(|app, _, _, cx| {
                    app.staff.matters.graph = true;
                    cx.notify();
                })),
        );
        for done in [false, true] {
            let items: Vec<_> = map
                .nodes
                .iter()
                .filter(|n| {
                    matches!(
                        n.category,
                        MapNodeCategory::Execution
                            | MapNodeCategory::Prototype
                            | MapNodeCategory::Research
                    ) && n.status != NodeStatus::Excluded
                        && (n.status == NodeStatus::Done) == done
                })
                .collect();
            if items.is_empty() {
                continue;
            }
            list = list.child(
                div()
                    .flex_none()
                    .text_color(rgba(theme.text_secondary))
                    .child(format!(
                        "{}  {}",
                        t(if done {
                            "staff.wishes.section_done"
                        } else {
                            "staff.matter.tasks"
                        }),
                        items.len()
                    )),
            );
            for n in items {
                let id = n.id.clone();
                let status =
                    super::knowledge_map_nodes::node_status_label(n, map.host_schedule.is_some());
                list = list.child(
                    div()
                        .id(gpui::SharedString::from(format!("matter-node-{id}")))
                        .flex_none()
                        .rounded(px(8.))
                        .px(px(8.))
                        .py(px(9.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(theme.panel_high)))
                        .active(|s| s.bg(rgba(theme.graphite)))
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .child(n.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgba(theme.text_secondary))
                                .child(status),
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.staff.ws.selected_node_id = Some(id.clone());
                            cx.notify();
                        })),
                );
            }
        }
        body.child(list)
    }
}

pub(super) fn actionable_human_checkpoint(map: &KnowledgeMap) -> Option<(&MapNode, bool)> {
    if !brain::lane::map_worker_continuation::actionable_ai_node_ids(map).is_empty() {
        return None;
    }
    if let Some(node) = map.nodes.iter().find(|n| {
        matches!(n.actor, NodeActor::Hitl | NodeActor::Me)
            && n.category != MapNodeCategory::Destination
            && matches!(n.status, NodeStatus::Ready | NodeStatus::WaitingHitl)
            && n.pending_question_id.is_none()
    }) {
        return Some((node, false));
    }
    let metrics = brain::knowledge_map::compute_metrics(map);
    if !map.automatic_delivery()
        && metrics.remaining_count == 0
        && metrics.fog_count == 0
        && brain::lane::map_worker_continuation::ready_for_review(map)
    {
        if let Some(dest) = map.nodes.iter().find(|n| {
            n.id == map.destination_id
                && n.status != NodeStatus::Done
                && n.status != NodeStatus::Excluded
        }) {
            return Some((dest, true));
        }
    }
    None
}
