//! 愿望清单持久化：按工作空间串行加锁、原子落盘、版本号单调递进、软删除/恢复与运行中保护。

use super::{now_ms, WorkspaceSessionStore};
use crate::knowledge_map::{MapError, WorkspaceAreaCatalog};
use norma::protocol::{Wish, WishCreator, WishOwner, WishStatus};
use std::fs;
use std::io;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WishListSnapshot {
    pub wishes: Vec<Wish>,
    pub version: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WishStoreError {
    NotFound,
    AlreadyDeleted,
    NotDeleted,
    RunningProtected,
    Changed,
    InvalidStatus,
    Io(String),
}

impl WorkspaceSessionStore {
    pub(crate) fn read_wishes_unlocked(&self, desktop_workspace_id: &str) -> io::Result<Vec<Wish>> {
        let path = self.wishes_path(desktop_workspace_id);
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn write_wishes_unlocked(
        &self,
        desktop_workspace_id: &str,
        wishes: &[Wish],
    ) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(wishes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        crate::persistence::atomic_write(&self.wishes_path(desktop_workspace_id), &bytes)
    }

    pub fn list_wishes(&self, desktop_workspace_id: &str) -> io::Result<Vec<Wish>> {
        Ok(self.list_wishes_versioned(desktop_workspace_id)?.wishes)
    }

    pub fn list_wishes_versioned(
        &self,
        desktop_workspace_id: &str,
    ) -> io::Result<WishListSnapshot> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let wishes = self.read_wishes_unlocked(desktop_workspace_id)?;
        Ok(WishListSnapshot {
            wishes,
            version: *guard,
        })
    }

    pub fn user_create_wish(
        &self,
        desktop_workspace_id: &str,
        title: String,
        owner: WishOwner,
        area_id: Option<String>,
        project_name: Option<String>,
    ) -> Result<(Wish, WishListSnapshot), WishStoreError> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut wishes = self
            .read_wishes_unlocked(desktop_workspace_id)
            .map_err(|e| WishStoreError::Io(e.to_string()))?;
        let now = now_ms();
        let wish = Wish {
            id: format!("w-{}", uuid::Uuid::new_v4().simple()),
            title,
            note: None,
            owner,
            created_by: WishCreator::User,
            area_id,
            project_name_snapshot: project_name,
            status: WishStatus::Open,
            previous_status: None,
            map_id: None,
            created_at_ms: now,
            updated_at_ms: now,
        };
        wishes.insert(0, wish.clone());
        self.write_wishes_unlocked(desktop_workspace_id, &wishes)
            .map_err(|e| WishStoreError::Io(e.to_string()))?;
        *guard = guard.saturating_add(1);
        Ok((
            wish,
            WishListSnapshot {
                wishes,
                version: *guard,
            },
        ))
    }

    pub fn user_set_wish_status(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
        status: WishStatus,
    ) -> Result<(Wish, WishListSnapshot), WishStoreError> {
        self.set_wish_and_workers(desktop_workspace_id, wish_id, status, false)
    }

    pub fn set_wish_and_workers(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
        status: WishStatus,
        stop_workers: bool,
    ) -> Result<(Wish, WishListSnapshot), WishStoreError> {
        self.edit_user_wish(desktop_workspace_id, wish_id, |wish| {
            if status == WishStatus::Archived {
                return Err(WishStoreError::InvalidStatus);
            }
            if stop_workers && status == WishStatus::Done {
                if let Some(id) = wish.map_id.as_ref() {
                    self.cancel_hosted_wish(desktop_workspace_id, id, wish_id)
                        .map_err(|e| WishStoreError::Io(e.to_string()))?;
                    if let Some(mut run) = self
                        .load_worker_run(desktop_workspace_id, id)
                        .map_err(|e| WishStoreError::Io(e.to_string()))?
                    {
                        run.status = norma::protocol::MapWorkerStatus::Idle;
                        run.queued_messages = 0;
                        run.pause_reason = None;
                        run.last_error = None;
                        self.save_worker_run(desktop_workspace_id, &run)
                            .map_err(|e| WishStoreError::Io(e.to_string()))?;
                    }
                }
            }
            wish.status = status;
            Ok(())
        })
    }

    pub fn user_toggle_wish_owner(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
    ) -> Result<(Wish, WishListSnapshot), WishStoreError> {
        self.edit_user_wish(desktop_workspace_id, wish_id, |wish| {
            wish.owner = match wish.owner {
                WishOwner::Me => WishOwner::Agent,
                WishOwner::Agent => WishOwner::Me,
            };
            Ok(())
        })
    }

    pub fn bind_draft_project(
        &self,
        workspace: &str,
        wish_id: &str,
        map_id: &str,
        area_id: String,
        name: String,
    ) -> Result<(Wish, WishListSnapshot), WishStoreError> {
        self.edit_user_wish(workspace, wish_id, |wish| {
            if wish.status != WishStatus::Open
                || wish.area_id.is_some()
                || wish.map_id.as_deref() != Some(map_id)
                || self
                    .read_map_direct_unlocked(workspace, map_id)
                    .map_err(|e| WishStoreError::Io(e.to_string()))?
                    .is_none_or(|map| map.execution_approved || map.wish_id != wish_id)
            {
                return Err(WishStoreError::Changed);
            }
            wish.area_id = Some(area_id);
            wish.project_name_snapshot = Some(name);
            Ok(())
        })
    }

    fn edit_user_wish(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
        edit: impl FnOnce(&mut Wish) -> Result<(), WishStoreError>,
    ) -> Result<(Wish, WishListSnapshot), WishStoreError> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut wishes = self
            .read_wishes_unlocked(desktop_workspace_id)
            .map_err(|e| WishStoreError::Io(e.to_string()))?;
        let wish = wishes
            .iter_mut()
            .find(|w| w.id == wish_id)
            .ok_or(WishStoreError::NotFound)?;
        if wish.status == WishStatus::Archived {
            return Err(WishStoreError::AlreadyDeleted);
        }
        edit(wish)?;
        wish.updated_at_ms = now_ms();
        let updated = wish.clone();
        self.write_wishes_unlocked(desktop_workspace_id, &wishes)
            .map_err(|e| WishStoreError::Io(e.to_string()))?;
        *guard = guard.saturating_add(1);
        Ok((
            updated,
            WishListSnapshot {
                wishes,
                version: *guard,
            },
        ))
    }

    /// 软删除愿望（`Archived`）：仅修改 `wishes.json`，完整保留关联推进图和决策账本；运行中愿望拒绝删除且不中断任务。
    pub fn user_archive_wish(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
    ) -> Result<(Wish, WishListSnapshot), WishStoreError> {
        self.archive_wish(desktop_workspace_id, wish_id, None)
    }

    pub fn user_archive_confirmed_wish(
        &self,
        desktop_workspace_id: &str,
        confirmed: &Wish,
    ) -> Result<(Wish, WishListSnapshot), WishStoreError> {
        self.archive_wish(desktop_workspace_id, &confirmed.id, Some(confirmed))
    }

    fn archive_wish(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
        confirmed: Option<&Wish>,
    ) -> Result<(Wish, WishListSnapshot), WishStoreError> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut wishes = self
            .read_wishes_unlocked(desktop_workspace_id)
            .map_err(|e| WishStoreError::Io(e.to_string()))?;
        let idx = wishes
            .iter()
            .position(|w| w.id == wish_id)
            .ok_or(WishStoreError::NotFound)?;
        if wishes[idx].status == WishStatus::Archived {
            return Err(WishStoreError::AlreadyDeleted);
        }
        if confirmed.is_some_and(|expected| expected != &wishes[idx]) {
            return Err(WishStoreError::Changed);
        }
        if self
            .is_wish_running_on_disk_unlocked(desktop_workspace_id, &wishes[idx])
            .map_err(|e| WishStoreError::Io(e.to_string()))?
        {
            return Err(WishStoreError::RunningProtected);
        }
        let prev = wishes[idx].status;
        wishes[idx].previous_status = Some(prev);
        wishes[idx].status = WishStatus::Archived;
        wishes[idx].updated_at_ms = now_ms();
        let updated = wishes[idx].clone();
        self.write_wishes_unlocked(desktop_workspace_id, &wishes)
            .map_err(|e| WishStoreError::Io(e.to_string()))?;
        *guard = guard.saturating_add(1);
        Ok((
            updated,
            WishListSnapshot {
                wishes,
                version: *guard,
            },
        ))
    }

    /// 恢复已软删除愿望，按 `previous_status` 还原为 `Open` 或 `Done` 并保留原有 `map_id`。
    pub fn user_restore_wish(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
    ) -> Result<(Wish, WishListSnapshot), WishStoreError> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut wishes = self
            .read_wishes_unlocked(desktop_workspace_id)
            .map_err(|e| WishStoreError::Io(e.to_string()))?;
        let wish = wishes
            .iter_mut()
            .find(|w| w.id == wish_id)
            .ok_or(WishStoreError::NotFound)?;
        if wish.status != WishStatus::Archived {
            return Err(WishStoreError::NotDeleted);
        }
        wish.status = match wish.previous_status.take() {
            Some(WishStatus::Done) => WishStatus::Done,
            _ => WishStatus::Open,
        };
        wish.updated_at_ms = now_ms();
        let updated = wish.clone();
        self.write_wishes_unlocked(desktop_workspace_id, &wishes)
            .map_err(|e| WishStoreError::Io(e.to_string()))?;
        *guard = guard.saturating_add(1);
        Ok((
            updated,
            WishListSnapshot {
                wishes,
                version: *guard,
            },
        ))
    }

    /// 幕僚创建愿望（D10/D27：允许在用户要求时建未勾选 `Me` 愿望，始终以 `WishStatus::Open` 创建）。
    pub fn staff_create_wish(
        &self,
        desktop_workspace_id: &str,
        owner: WishOwner,
        title: String,
        area_id: Option<String>,
        project_name: Option<String>,
        note: Option<String>,
    ) -> io::Result<Wish> {
        Ok(self
            .staff_create_wish_versioned(
                desktop_workspace_id,
                owner,
                title,
                area_id,
                project_name,
                note,
            )?
            .0)
    }

    pub fn staff_create_wish_versioned(
        &self,
        desktop_workspace_id: &str,
        owner: WishOwner,
        title: String,
        area_id: Option<String>,
        project_name: Option<String>,
        note: Option<String>,
    ) -> io::Result<(Wish, WishListSnapshot)> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut wishes = self.read_wishes_unlocked(desktop_workspace_id)?;
        let now = now_ms();
        let wish = Wish {
            id: format!("w-{}", uuid::Uuid::new_v4().simple()),
            title,
            note,
            owner,
            created_by: WishCreator::Staff,
            area_id,
            project_name_snapshot: project_name,
            status: WishStatus::Open,
            previous_status: None,
            map_id: None,
            created_at_ms: now,
            updated_at_ms: now,
        };
        wishes.insert(0, wish.clone());
        self.write_wishes_unlocked(desktop_workspace_id, &wishes)?;
        *guard = guard.saturating_add(1);
        Ok((
            wish,
            WishListSnapshot {
                wishes,
                version: *guard,
            },
        ))
    }

    /// 幕僚更新愿望：Rust 硬拦截任何对 `Me` 愿望或已删除愿望的修改。
    pub fn staff_update_wish(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
        title: Option<String>,
        note: Option<String>,
        area_id: Option<Option<String>>,
        catalog: &WorkspaceAreaCatalog,
    ) -> Result<Wish, MapError> {
        Ok(self
            .staff_update_wish_versioned(
                desktop_workspace_id,
                wish_id,
                title,
                note,
                area_id,
                catalog,
            )?
            .0)
    }

    pub fn staff_update_wish_versioned(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
        title: Option<String>,
        note: Option<String>,
        area_id: Option<Option<String>>,
        catalog: &WorkspaceAreaCatalog,
    ) -> Result<(Wish, WishListSnapshot), MapError> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut wishes = self
            .read_wishes_unlocked(desktop_workspace_id)
            .map_err(|e| MapError::new("wish.io_error", e.to_string(), "Retry later"))?;
        let wish = wishes
            .iter_mut()
            .find(|w| w.id == wish_id && w.status != WishStatus::Archived)
            .ok_or_else(|| {
                MapError::new("wish.not_found", wish_id, "Call `norma brain wish list`")
            })?;
        if wish.owner == WishOwner::Me {
            return Err(MapError::new(
                "staff.denied.wish_me_mutation",
                format!("AI cannot modify personal Me wish `{wish_id}`"),
                "Only the user can edit or complete personal Me wishes",
            ));
        }
        if let Some(title) = title {
            wish.title = title;
        }
        if let Some(note) = note {
            wish.note = Some(note);
        }
        if let Some(next_area) = area_id {
            if let Some(id) = next_area.as_deref() {
                let Some(name) = catalog.name_of(id) else {
                    return Err(MapError::new(
                        "map.invalid_area_id",
                        format!("area `{id}` does not belong to this workspace"),
                        format!("Use one of: {:?}", catalog.valid_ids()),
                    ));
                };
                wish.project_name_snapshot = Some(name.to_owned());
            } else {
                wish.project_name_snapshot = None;
            }
            wish.area_id = next_area;
        }
        wish.updated_at_ms = now_ms();
        let updated = wish.clone();
        self.write_wishes_unlocked(desktop_workspace_id, &wishes)
            .map_err(|e| MapError::new("wish.io_error", e.to_string(), "Retry later"))?;
        *guard = guard.saturating_add(1);
        Ok((
            updated,
            WishListSnapshot {
                wishes,
                version: *guard,
            },
        ))
    }

    fn is_wish_running_on_disk_unlocked(
        &self,
        desktop_workspace_id: &str,
        wish: &Wish,
    ) -> io::Result<bool> {
        let Some(map_id) = wish.map_id.as_deref() else {
            return Ok(false);
        };
        let map = self
            .read_map_direct_unlocked(desktop_workspace_id, map_id)?
            .filter(|m| m.id == map_id && m.wish_id == wish.id)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "missing or mismatched wish map")
            })?;
        let run = self.load_worker_run(desktop_workspace_id, map_id)?;
        if map
            .host_schedule
            .as_ref()
            .is_some_and(|s| s.attempt.is_some())
            || run.as_ref().is_some_and(|r| r.status.is_active())
            || map.nodes.iter().any(|node| {
                node.protects_wish_from_deletion()
                    && !(map.host_schedule.is_none() && node.stale_worker_node(run.as_ref()))
            })
        {
            return Ok(true);
        }
        Ok(self
            .read_session_unlocked(desktop_workspace_id)?
            .is_some_and(|meta| {
                meta.active_workers.iter().any(|worker| {
                    worker.protects_wish_from_deletion()
                        && worker.map_ref.as_ref().is_some_and(|r| r.map_id == map_id)
                })
            }))
    }
}
