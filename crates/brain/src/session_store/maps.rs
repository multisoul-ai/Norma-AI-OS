//! 知识地图持久化与领域写操作封装。

use super::{now_ms, WishListSnapshot, WorkspaceSessionStore};
use crate::knowledge_map::{
    apply_patch, create_map, expand_fog, set_node_status, set_node_status_as_worker,
    user_complete_node, user_exclude_node, user_restore_node, MapError, MapReceipt,
    NodeStatusUpdate, WorkspaceAreaCatalog,
};
use norma::protocol::{ChartMapPayload, ExpandFogPayload, KnowledgeMap, MapPatchOp, WishStatus};
use std::fs;
use std::io;

pub struct ExpandFogRequest<'a> {
    pub desktop_workspace_id: &'a str,
    pub map_id: &'a str,
    pub expected_revision: u64,
    pub fog_node_id: &'a str,
    pub payload: ExpandFogPayload,
    pub catalog: &'a WorkspaceAreaCatalog,
    pub anchor_seq: Option<u64>,
}

impl WorkspaceSessionStore {
    pub(crate) fn read_map_direct_unlocked(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
    ) -> io::Result<Option<KnowledgeMap>> {
        let Ok(path) = self.map_path(desktop_workspace_id, map_id) else {
            return Ok(None);
        };
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn load_map(
        &self,
        desktop_workspace_id: &str,
        map_id_or_wish_id: &str,
    ) -> io::Result<Option<KnowledgeMap>> {
        if let Some(map) = self.read_map_direct_unlocked(desktop_workspace_id, map_id_or_wish_id)? {
            return Ok(Some(map));
        }
        let wishes = self.list_wishes(desktop_workspace_id)?;
        if let Some(map_id) = wishes
            .iter()
            .find(|w| w.id == map_id_or_wish_id)
            .and_then(|w| w.map_id.as_deref())
        {
            return self.read_map_direct_unlocked(desktop_workspace_id, map_id);
        }
        Ok(None)
    }

    pub fn load_active_map(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
    ) -> Result<KnowledgeMap, MapError> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        self.require_active_map_unlocked(desktop_workspace_id, map_id)
    }

    pub fn list_maps(&self, desktop_workspace_id: &str) -> io::Result<Vec<KnowledgeMap>> {
        let dir = self.maps_dir(desktop_workspace_id);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            if path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|name| name.ends_with(".worker.json"))
            {
                continue;
            }
            if let Ok(bytes) = fs::read(&path) {
                if let Ok(map) = serde_json::from_slice::<KnowledgeMap>(&bytes) {
                    out.push(map);
                }
            }
        }
        Ok(out)
    }

    /// 只更新派发配置，避免启动时把 UI 的旧图覆盖到刚完成的节点上。
    pub fn install_worker_config(
        &self,
        ws: &str,
        requested: &KnowledgeMap,
    ) -> Result<KnowledgeMap, MapError> {
        let lock = self.lock_workspace(ws);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut current = self.require_active_map_unlocked(ws, &requested.id)?;
        if current.host_schedule.is_some() {
            return self.install_host_config(ws, current, requested);
        }
        if current.destination_summary != requested.destination_summary
            || current.wish_id != requested.wish_id
        {
            return Err(MapError::new(
                "map.conflict_revision",
                "Goal changed",
                "Reload map",
            ));
        }
        current.execution_approved = requested.execution_approved;
        let pinned = current
            .worker_config
            .as_ref()
            .and_then(|cfg| cfg.grant.clone());
        let next = requested
            .worker_config
            .as_ref()
            .and_then(|cfg| cfg.grant.as_ref());
        if pinned.as_ref().is_some_and(|old| {
            next.is_none_or(|g| {
                g.confirmed_at_ms < old.confirmed_at_ms
                    || (g.confirmed_at_ms == old.confirmed_at_ms
                        && (g.confirmed_goal != old.confirmed_goal
                            || g.restricted != old.restricted
                            || g.project_roots != old.project_roots))
            })
        }) {
            return Err(MapError::new(
                "map.conflict_revision",
                "Authorization changed",
                "Reload map",
            ));
        }
        current.worker_config = requested.worker_config.clone();
        if let Some(grant) = current
            .worker_config
            .as_mut()
            .and_then(|cfg| cfg.grant.as_mut())
        {
            if let Some(old) = pinned.filter(|p| p.confirmed_at_ms == grant.confirmed_at_ms) {
                *grant = old;
            }
        }
        current.default_agent = requested.default_agent.clone();
        current.updated_at_ms = now_ms();
        self.write_map_locked(ws, &current)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        Ok(current)
    }

    pub(super) fn write_map_locked(
        &self,
        desktop_workspace_id: &str,
        map: &KnowledgeMap,
    ) -> io::Result<()> {
        if map.host_schedule.is_some() {
            self.ensure_host_owner()?;
        }
        let path = self.map_path(desktop_workspace_id, &map.id)?;
        let bytes = serde_json::to_vec_pretty(map)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        crate::persistence::atomic_write(&path, &bytes)
    }

    pub fn create_knowledge_map(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
        payload: ChartMapPayload,
        catalog: &WorkspaceAreaCatalog,
        anchor_seq: Option<u64>,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        let (map, receipt, _) = self.create_knowledge_map_versioned(
            desktop_workspace_id,
            wish_id,
            payload,
            catalog,
            anchor_seq,
        )?;
        Ok((map, receipt))
    }

    pub fn create_knowledge_map_versioned(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
        payload: ChartMapPayload,
        catalog: &WorkspaceAreaCatalog,
        anchor_seq: Option<u64>,
    ) -> Result<(KnowledgeMap, MapReceipt, WishListSnapshot), MapError> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut wishes = self
            .read_wishes_unlocked(desktop_workspace_id)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        let wish = wishes
            .iter_mut()
            .find(|w| w.id == wish_id && w.status != WishStatus::Archived)
            .ok_or_else(|| MapError::new("wish.not_found", wish_id, "Create the wish first"))?;
        if let Some(existing) = &wish.map_id {
            return Err(MapError::new(
                "map.already_exists",
                format!("wish `{wish_id}` already has map `{existing}`"),
                format!("Use `norma brain map patch {existing}` instead"),
            ));
        }
        let map_id = format!("map-{}", uuid::Uuid::new_v4().simple());
        let (mut map, receipt) = create_map(
            map_id.clone(),
            wish_id,
            payload,
            catalog,
            now_ms(),
            anchor_seq,
        )?;
        if self.pilot_enabled() {
            crate::knowledge_map::hosted::enroll(&mut map);
            if let Some(host) = map.host_schedule.as_mut() {
                host.checks = std::env::var("NORMA_HOST_CHECKS_V1")
                    .ok()
                    .and_then(|json| serde_json::from_str(&json).ok())
                    .unwrap_or_default();
            }
        }
        self.write_map_locked(desktop_workspace_id, &map)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        wish.map_id = Some(map_id);
        wish.updated_at_ms = map.updated_at_ms;
        self.write_wishes_unlocked(desktop_workspace_id, &wishes)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        *guard = guard.saturating_add(1);
        Ok((
            map,
            receipt,
            WishListSnapshot {
                wishes,
                version: *guard,
            },
        ))
    }

    pub fn patch_knowledge_map(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        expected_revision: u64,
        ops: Vec<MapPatchOp>,
        catalog: &WorkspaceAreaCatalog,
        anchor_seq: Option<u64>,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        self.update_active_map(desktop_workspace_id, map_id, |map| {
            apply_patch(map, expected_revision, ops, catalog, now_ms(), anchor_seq)
        })
    }

    pub fn expand_knowledge_map_fog(
        &self,
        req: ExpandFogRequest<'_>,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        self.update_active_map(req.desktop_workspace_id, req.map_id, |map| {
            expand_fog(
                map,
                req.expected_revision,
                req.fog_node_id,
                req.payload,
                req.catalog,
                now_ms(),
                req.anchor_seq,
            )
        })
    }

    pub fn ai_set_node_status(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        update: NodeStatusUpdate,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        self.update_active_map(desktop_workspace_id, map_id, |map| {
            set_node_status(map, update)
        })
    }

    /// 供 `BrainRole::MapWorker` 更新节点状态（允许并发标记 `Running`）。
    pub fn worker_set_node_status(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        update: NodeStatusUpdate,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.require_active_map_unlocked(desktop_workspace_id, map_id)?;
        let receipt = set_node_status_as_worker(&mut map, update)?;
        self.write_map_locked(desktop_workspace_id, &map)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        Ok((map, receipt))
    }

    pub fn user_complete_map_node(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        node_id: &str,
        summary: Option<String>,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        self.update_active_map(desktop_workspace_id, map_id, |map| {
            user_complete_node(map, node_id, summary, now_ms())
        })
    }

    pub fn user_exclude_map_node(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        node_id: &str,
        reason: Option<String>,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        self.update_active_map(desktop_workspace_id, map_id, |map| {
            user_exclude_node(map, node_id, reason, now_ms())
        })
    }

    pub fn user_rework_map_node(
        &self,
        ws: &str,
        id: &str,
        node: &str,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        self.update_active_map(ws, id, |map| {
            crate::knowledge_map::hosted::rework(map, node)?;
            map.revision += 1;
            map.updated_at_ms = now_ms();
            Ok(MapReceipt::from_map(map, vec![node.to_owned()]))
        })
    }

    pub fn user_restore_map_node(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        node_id: &str,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        self.update_active_map(desktop_workspace_id, map_id, |map| {
            user_restore_node(map, node_id, now_ms())
        })
    }

    pub(super) fn require_active_map_unlocked(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
    ) -> Result<KnowledgeMap, MapError> {
        let wishes = self
            .read_wishes_unlocked(desktop_workspace_id)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        let map = match self
            .read_map_direct_unlocked(desktop_workspace_id, map_id)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?
        {
            Some(map) => map,
            None => {
                let resolved_id = wishes
                    .iter()
                    .find(|w| w.id == map_id)
                    .and_then(|w| w.map_id.as_deref());
                match resolved_id {
                    Some(id) => self
                        .read_map_direct_unlocked(desktop_workspace_id, id)
                        .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?,
                    None => None,
                }
                .ok_or_else(|| {
                    MapError::new(
                        "map.not_found",
                        format!("knowledge map `{map_id}` not found"),
                        "Call `norma brain wish list` or `norma brain map create`",
                    )
                })?
            }
        };
        if !wishes.iter().any(|w| {
            w.id == map.wish_id
                && w.status != WishStatus::Archived
                && (map.host_schedule.is_none() || w.map_id.as_ref() == Some(&map.id))
        }) {
            return Err(MapError::new(
                "wish.not_found",
                format!("wish `{}` is archived", map.wish_id),
                "Restore the wish before modifying its map",
            ));
        }
        Ok(map)
    }

    fn update_active_map(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        update: impl FnOnce(&mut KnowledgeMap) -> Result<MapReceipt, MapError>,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.require_active_map_unlocked(desktop_workspace_id, map_id)?;
        let receipt = update(&mut map)?;
        self.write_map_locked(desktop_workspace_id, &map)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        if map
            .nodes
            .iter()
            .any(|n| n.id == map.destination_id && n.status == norma::protocol::NodeStatus::Done)
        {
            if let Ok(Some(mut run)) = self.load_worker_run(desktop_workspace_id, &map.id) {
                run.status = norma::protocol::MapWorkerStatus::Completed;
                run.pause_reason = None;
                run.last_error = None;
                run.queued_messages = 0;
                run.last_activity_ms = now_ms();
                self.save_worker_run(desktop_workspace_id, &run)
                    .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
            }
        }
        Ok((map, receipt))
    }
}
