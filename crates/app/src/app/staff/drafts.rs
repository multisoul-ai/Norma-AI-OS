use super::*;
use brain::session_store::drafts::Drafts;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

#[derive(Default)]
pub(crate) struct DraftState {
    pub saved: Drafts,
    pub restored: bool,
    pub pending_restore: bool,
    pub writing: Option<(
        brain::lane::workspace_prompt::QueuedUserInput,
        brain::session_store::preferences::WorkspaceStaffPreferences,
    )>,
    ticket: Arc<AtomicU64>,
}

impl MultisoulApp {
    pub(crate) fn restore_staff_drafts(&mut self, saved: Drafts) {
        let ws = &mut self.staff.ws;
        if ws
            .session_meta
            .as_ref()
            .is_none_or(|meta| meta.session_id != saved.session)
        {
            return;
        }
        ws.drafts = DraftState {
            saved,
            pending_restore: true,
            ..Default::default()
        };
    }

    pub(super) fn restore_inputs(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let drafts = &mut self.staff.ws.drafts;
        if !drafts.pending_restore {
            return;
        }
        drafts.pending_restore = false;
        drafts.restored = true;
        let Some(key) = self.current_staff_image_key() else {
            return;
        };
        let book = &self.staff.ws.drafts.saved;
        if let (Some(value), Some(input)) = (book.parents.get(&key.task), &self.staff.input) {
            if input.read(cx).value().is_empty() {
                input.update(cx, |s, cx| s.set_value(value.clone(), window, cx));
            }
        }
        for (task, paths) in &book.images {
            if task == &key.task {
                if self.staff.images.is_empty() {
                    self.staff.images = paths.clone();
                }
            } else {
                self.staff
                    .image_drafts
                    .entry(StaffImageDraftKey {
                        workspace: key.workspace.clone(),
                        task: task.clone(),
                    })
                    .or_insert_with(|| paths.clone());
            }
        }
    }

    pub(crate) fn persist_inputs(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.workspace_session_store() else {
            return;
        };
        let Some(ws) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let Some(key) = self.staff.matters.parent.as_ref() else {
            return;
        };
        if key.workspace != format!("desktop-ws:{ws}") {
            return;
        }
        let focus = self
            .staff
            .ws
            .chat_wish()
            .map(|w| w.id.clone())
            .unwrap_or_default();
        let state = &mut self.staff.ws.drafts;
        if !state.restored {
            return;
        }
        let book = &mut state.saved;
        book.focus = Some(focus);
        if let Some(input) = &self.staff.input {
            let value = input.read(cx).value().to_string();
            if value.is_empty() {
                book.parents.remove(&key.task);
            } else {
                book.parents.insert(key.task.clone(), value);
            }
        }
        for ((owner, map, node), input) in &self.staff.matters.inputs {
            if owner != &ws {
                continue;
            }
            let values = book.children.entry(map.clone()).or_default();
            let value = input.read(cx).value().to_string();
            if value.is_empty() {
                values.remove(node);
            } else {
                values.insert(node.clone(), value);
            }
        }
        book.images = self
            .staff
            .image_drafts
            .iter()
            .filter(|(k, _)| k.workspace == key.workspace)
            .map(|(k, v)| (k.task.clone(), v.clone()))
            .collect();
        if let Some(slot) = self
            .staff
            .images_key
            .as_ref()
            .filter(|s| s.workspace == key.workspace && !self.staff.images.is_empty())
        {
            book.images
                .insert(slot.task.clone(), self.staff.images.clone());
        }
        let mut snapshot = book.clone();
        snapshot.pending.extend(state.writing.clone());
        snapshot.pending.extend(
            self.staff
                .ws
                .pending_wake
                .queued_inputs
                .iter()
                .cloned()
                .zip(self.staff.ws.queued_model_snapshots.iter().cloned()),
        );
        book.generation += 1;
        snapshot.generation = book.generation;
        let ticket = state.ticket.clone();
        ticket.store(snapshot.generation, Ordering::Release);
        cx.background_executor()
            .spawn(async move {
                if ticket.load(Ordering::Acquire) == snapshot.generation {
                    if let Err(e) = store.save_drafts(&ws, &snapshot) {
                        tracing::warn!(%e,"保存幕僚草稿失败");
                    }
                }
            })
            .detach();
    }
}
