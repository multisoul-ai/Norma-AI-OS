//! 用户愿望主权操作：创建、勾选完成、软删除（含运行中保护与确认弹窗）和恢复，串行持久化并同步版本号。

use super::*;
use crate::app::staff::workspace_state::PendingWishOp;
use brain::session_store::{WishListSnapshot, WishStoreError, WorkspaceSessionStore};
use norma::protocol::{Wish, WishOwner, WishStatus};
use std::sync::Arc;

fn fallback_on_stale(
    store: &WorkspaceSessionStore,
    ws: &str,
    result: &Result<(Wish, WishListSnapshot), WishStoreError>,
) -> Option<WishListSnapshot> {
    matches!(
        result,
        Err(WishStoreError::NotFound
            | WishStoreError::AlreadyDeleted
            | WishStoreError::NotDeleted
            | WishStoreError::Changed)
    )
    .then(|| store.list_wishes_versioned(ws).ok())
    .flatten()
}

enum WishOpOutcome {
    Created(Result<(Wish, WishListSnapshot), WishStoreError>),
    Updated {
        result: Result<(Wish, WishListSnapshot), WishStoreError>,
        map: Option<Box<norma::protocol::KnowledgeMap>>,
        fallback_snapshot: Option<WishListSnapshot>,
    },
    Deleted {
        result: Result<(Wish, WishListSnapshot), WishStoreError>,
        fallback_snapshot: Option<WishListSnapshot>,
        prev_visible_order: Vec<String>,
        was_effectively_focused: bool,
    },
    Restored {
        result: Result<(Wish, WishListSnapshot), WishStoreError>,
        fallback_snapshot: Option<WishListSnapshot>,
    },
}

impl MultisoulApp {
    pub(crate) fn user_create_wish(
        &mut self,
        title: String,
        owner: WishOwner,
        area_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let title = title.trim().to_owned();
        if title.is_empty() {
            return;
        }
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        let project_name = area_id
            .as_deref()
            .and_then(|id| self.workspace_area_catalog().name_of(id).map(str::to_owned));
        self.staff.ws.wish_error = None;
        self.enqueue_wish_op(
            PendingWishOp::Create {
                ws_id,
                title,
                owner,
                area_id,
                project_name,
            },
            cx,
        );
    }

    pub(crate) fn user_set_wish_status(
        &mut self,
        wish_id: &str,
        status: WishStatus,
        stop_workers: bool,
        cx: &mut Context<Self>,
    ) {
        self.staff.ws.wish_complete_confirm = None;
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        if stop_workers {
            self.stop_wish_map_worker(wish_id, cx);
            for (area_id, _dispatch, card_id) in self.staff.ws.active_workers_for_wish(wish_id) {
                if let Some(s) = self
                    .desktop_workspace
                    .sessions
                    .get(&(ws_id.clone(), area_id))
                    .cloned()
                {
                    s.update(cx, |app, _| app.interrupt_agent_by_user(card_id));
                }
            }
        }
        self.staff.ws.wish_error = None;
        self.enqueue_wish_op(
            PendingWishOp::SetStatus {
                ws_id,
                wish_id: wish_id.to_owned(),
                stop_workers,
                status,
            },
            cx,
        );
    }

    /// 打开删除愿望确认弹窗；若愿望正处于运行中保护态，直接拒绝并给出提示，不中断任务。
    pub(crate) fn user_request_delete_wish(&mut self, wish_id: String, cx: &mut Context<Self>) {
        let Some(wish) = self
            .staff
            .ws
            .wishes
            .iter()
            .find(|w| w.id == wish_id && w.status != WishStatus::Archived)
            .cloned()
        else {
            return;
        };
        if self.staff.ws.wish_running_protection(&wish.id).is_some() {
            self.staff.ws.wish_delete_confirm = None;
            self.staff.ws.wish_error = Some(ui::i18n::message(
                "staff.wishes.delete_blocked_running",
                &[],
            ));
            cx.notify();
            return;
        }
        self.staff.ws.wish_error = None;
        self.staff.ws.wish_delete_confirm = Some(wish);
        cx.notify();
    }

    pub(crate) fn user_cancel_delete_wish(&mut self, cx: &mut Context<Self>) {
        self.staff.ws.wish_delete_confirm = None;
        cx.notify();
    }

    /// 确认软删除愿望：二次校验运行中保护，串行落盘并保留关联推进图与决策记录。
    pub(crate) fn user_confirm_delete_wish(&mut self, wish_id: String, cx: &mut Context<Self>) {
        if self
            .staff
            .ws
            .wish_delete_confirm
            .as_ref()
            .is_none_or(|wish| wish.id != wish_id)
        {
            return;
        }
        let Some(confirmed) = self.staff.ws.wish_delete_confirm.take() else {
            return;
        };
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        if self.staff.ws.wish_running_protection(&wish_id).is_some() {
            self.staff.ws.wish_error = Some(ui::i18n::message(
                "staff.wishes.delete_blocked_running",
                &[],
            ));
            cx.notify();
            return;
        }
        let prev_visible_order = self.staff.ws.visible_active_wish_ids();
        let was_effectively_focused = self
            .staff
            .ws
            .focused_wish()
            .is_some_and(|w| w.id == wish_id);
        self.staff.ws.wish_error = None;
        self.enqueue_wish_op(
            PendingWishOp::Delete {
                ws_id,
                confirmed,
                prev_visible_order,
                was_effectively_focused,
            },
            cx,
        );
    }

    /// 恢复已软删除愿望，还原到删除前的状态并重新聚焦其关联推进图。
    pub(crate) fn user_restore_wish(&mut self, wish_id: String, cx: &mut Context<Self>) {
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        self.staff.ws.wish_error = None;
        self.enqueue_wish_op(PendingWishOp::Restore { ws_id, wish_id }, cx);
    }

    pub(super) fn reject_archived_task_op(
        &self,
        op: &norma::protocol::StaffOp,
    ) -> Option<gpui::Task<Result<String, String>>> {
        let map_ref = match op {
            norma::protocol::StaffOp::Assign { map_ref, .. }
            | norma::protocol::StaffOp::Propose { map_ref, .. } => map_ref.as_ref(),
            _ => None,
        }?;
        self.staff
            .ws
            .is_map_wish_archived(&map_ref.map_id)
            .then(|| {
                gpui::Task::ready(Ok(serde_json::json!({
                    "ok": false,
                    "code": "wish.not_found",
                    "details": map_ref.map_id,
                })
                .to_string()))
            })
    }

    pub(crate) fn enqueue_wish_op(&mut self, op: PendingWishOp, cx: &mut Context<Self>) {
        self.staff.ws.pending_wish_ops.push_back(op);
        if self.staff.ws.wish_op_running.is_none() {
            self.drain_next_wish_op(cx);
        }
    }

    fn drain_next_wish_op(&mut self, cx: &mut Context<Self>) {
        while let Some(op) = self.staff.ws.pending_wish_ops.pop_front() {
            let ws_id = op.workspace_id().to_owned();
            let active_loaded = self.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str())
                && self.staff.ws.loaded_workspace_id.as_deref() == Some(ws_id.as_str());
            if let PendingWishOp::Delete { confirmed, .. } = &op {
                if active_loaded
                    && self
                        .staff
                        .ws
                        .wish_running_protection(&confirmed.id)
                        .is_some()
                {
                    self.staff.ws.wish_error = Some(ui::i18n::message(
                        "staff.wishes.delete_blocked_running",
                        &[],
                    ));
                    cx.notify();
                    continue;
                }
            }
            let Some(store) = self.workspace_session_store() else {
                if active_loaded {
                    self.staff.ws.wish_error =
                        Some(ui::i18n::message("staff.wishes.save_failed", &[]));
                    cx.notify();
                }
                continue;
            };
            self.spawn_wish_op(ws_id, store, op, cx);
            return;
        }
    }

    fn spawn_wish_op(
        &mut self,
        ws_id: String,
        store: Arc<WorkspaceSessionStore>,
        op: PendingWishOp,
        cx: &mut Context<Self>,
    ) {
        if let PendingWishOp::Delete { confirmed, .. } = &op {
            if self.staff.ws.loaded_workspace_id.as_deref() == Some(ws_id.as_str()) {
                self.staff.ws.deleting_wish_id = Some(confirmed.id.clone());
            }
        }
        let operation = Arc::new(());
        self.staff.ws.wish_op_running = Some(operation.clone());
        let bg_ws = ws_id.clone();
        let work = cx.background_executor().spawn(async move {
            match op {
                PendingWishOp::Create {
                    title,
                    owner,
                    area_id,
                    project_name,
                    ..
                } => WishOpOutcome::Created(store.user_create_wish(
                    &bg_ws,
                    title,
                    owner,
                    area_id,
                    project_name,
                )),
                PendingWishOp::ToggleOwner { wish_id, .. } => {
                    let result = store.user_toggle_wish_owner(&bg_ws, &wish_id);
                    let fallback_snapshot = fallback_on_stale(&store, &bg_ws, &result);
                    WishOpOutcome::Updated {
                        result,
                        map: None,
                        fallback_snapshot,
                    }
                }
                PendingWishOp::SetStatus {
                    wish_id,
                    status,
                    stop_workers,
                    ..
                } => {
                    let result = store.set_wish_and_workers(&bg_ws, &wish_id, status, stop_workers);
                    let fallback_snapshot = fallback_on_stale(&store, &bg_ws, &result);
                    let map = result
                        .as_ref()
                        .ok()
                        .filter(|_| stop_workers)
                        .and_then(|(wish, _)| wish.map_id.as_ref())
                        .and_then(|id| store.load_map(&bg_ws, id).ok().flatten())
                        .map(Box::new);
                    WishOpOutcome::Updated {
                        result,
                        map,
                        fallback_snapshot,
                    }
                }
                PendingWishOp::Delete {
                    confirmed,
                    prev_visible_order,
                    was_effectively_focused,
                    ..
                } => {
                    let result = store.user_archive_confirmed_wish(&bg_ws, &confirmed);
                    let fallback_snapshot = fallback_on_stale(&store, &bg_ws, &result);
                    WishOpOutcome::Deleted {
                        result,
                        fallback_snapshot,
                        prev_visible_order,
                        was_effectively_focused,
                    }
                }
                PendingWishOp::Restore { wish_id, .. } => {
                    let result = store.user_restore_wish(&bg_ws, &wish_id);
                    let fallback_snapshot = fallback_on_stale(&store, &bg_ws, &result);
                    WishOpOutcome::Restored {
                        result,
                        fallback_snapshot,
                    }
                }
            }
        });

        cx.spawn(async move |app, cx| {
            let outcome = work.await;
            let _ = app.update(cx, |app, cx| {
                if app
                    .staff
                    .ws
                    .wish_op_running
                    .as_ref()
                    .is_none_or(|current| !Arc::ptr_eq(current, &operation))
                {
                    return;
                }
                app.staff.ws.wish_op_running = None;
                app.staff.ws.deleting_wish_id = None;
                if app.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str())
                    && app.staff.ws.loaded_workspace_id.as_deref() == Some(ws_id.as_str())
                {
                    app.finish_wish_op(outcome, cx);
                }
                app.drain_next_wish_op(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_wish_op(&mut self, outcome: WishOpOutcome, cx: &mut Context<Self>) {
        match outcome {
            WishOpOutcome::Created(Ok((wish, snap))) => {
                self.staff.ws.wish_error = None;
                self.staff
                    .ws
                    .apply_wishes_snapshot(snap.wishes, snap.version);
                self.staff.ws.show_wish(wish.id, None);
            }
            WishOpOutcome::Created(Err(err)) => {
                tracing::warn!(?err, "创建愿望落盘失败");
                self.staff.ws.wish_error = Some(ui::i18n::message("staff.wishes.save_failed", &[]));
            }
            WishOpOutcome::Updated {
                result: Ok((_, snap)),
                map,
                ..
            } => {
                if let Some(map) = map {
                    if self
                        .staff
                        .ws
                        .maps
                        .get(&map.id)
                        .is_none_or(|old| old.revision <= map.revision)
                    {
                        self.staff.ws.maps.insert(map.id.clone(), *map);
                    }
                }
                self.staff.ws.wish_error = None;
                self.staff
                    .ws
                    .apply_wishes_snapshot(snap.wishes, snap.version);
            }
            WishOpOutcome::Updated {
                result: Err(err),
                fallback_snapshot,
                ..
            } => {
                if let Some(snap) = fallback_snapshot {
                    self.staff
                        .ws
                        .apply_wishes_snapshot(snap.wishes, snap.version);
                }
                tracing::warn!(?err, "更新愿望落盘失败");
                self.staff.ws.wish_error = Some(ui::i18n::message("staff.wishes.save_failed", &[]));
            }
            WishOpOutcome::Deleted {
                result: Ok((wish, snap)),
                prev_visible_order,
                was_effectively_focused,
                ..
            } => {
                self.staff.ws.wish_error = None;
                self.staff
                    .ws
                    .apply_wishes_snapshot(snap.wishes, snap.version);
                self.staff.ws.reconcile_after_wish_deleted(
                    &wish.id,
                    wish.map_id.as_deref(),
                    &prev_visible_order,
                    was_effectively_focused,
                );
                let text = ui::i18n::message(
                    "staff.wishes.deleted_toast",
                    &[("title", wish.title.clone())],
                );
                self.show_staff_wish_toast(text, Some(wish.id), cx);
            }
            WishOpOutcome::Deleted {
                result: Err(err),
                fallback_snapshot,
                ..
            } => {
                if let Some(snap) = fallback_snapshot {
                    self.staff
                        .ws
                        .apply_wishes_snapshot(snap.wishes, snap.version);
                }
                let key = match err {
                    WishStoreError::RunningProtected => Some("staff.wishes.delete_blocked_running"),
                    WishStoreError::AlreadyDeleted => None,
                    WishStoreError::NotFound => Some("staff.wishes.not_found"),
                    WishStoreError::Changed => Some("staff.wishes.delete_changed"),
                    WishStoreError::InvalidStatus
                    | WishStoreError::NotDeleted
                    | WishStoreError::Io(_) => {
                        tracing::warn!(?err, "删除愿望落盘失败");
                        Some("staff.wishes.delete_failed")
                    }
                };
                self.staff.ws.wish_error = key.map(|k| ui::i18n::message(k, &[]));
            }
            WishOpOutcome::Restored {
                result: Ok((wish, snap)),
                ..
            } => {
                self.staff.ws.wish_error = None;
                self.staff
                    .ws
                    .apply_wishes_snapshot(snap.wishes, snap.version);
                self.staff.ws.reconcile_after_wish_restored(&wish);
                let text =
                    ui::i18n::message("staff.wishes.restored_toast", &[("title", wish.title)]);
                self.show_staff_wish_toast(text, None, cx);
            }
            WishOpOutcome::Restored {
                result: Err(err),
                fallback_snapshot,
            } => {
                if let Some(snap) = fallback_snapshot {
                    self.staff
                        .ws
                        .apply_wishes_snapshot(snap.wishes, snap.version);
                }
                let key = match err {
                    WishStoreError::NotDeleted => None,
                    WishStoreError::NotFound => Some("staff.wishes.not_found"),
                    WishStoreError::RunningProtected
                    | WishStoreError::InvalidStatus
                    | WishStoreError::Changed
                    | WishStoreError::AlreadyDeleted
                    | WishStoreError::Io(_) => {
                        tracing::warn!(?err, "恢复愿望落盘失败");
                        Some("staff.wishes.restore_failed")
                    }
                };
                self.staff.ws.wish_error = key.map(|k| ui::i18n::message(k, &[]));
            }
        }
    }
}
