//! 知识地图持久化与领域写操作封装。

use super::{now_ms, WorkspaceSessionStore};
use crate::knowledge_map::{
    apply_patch, create_map, expand_fog, set_node_status, user_complete_node, user_exclude_node,
    user_restore_node, MapError, MapReceipt, NodeStatusUpdate, WorkspaceAreaCatalog,
};
use norma::protocol::{ChartMapPayload, ExpandFogPayload, KnowledgeMap, MapPatchOp};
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
    pub fn load_map(
        &self,
        desktop_workspace_id: &str,
        map_id_or_wish_id: &str,
    ) -> io::Result<Option<KnowledgeMap>> {
        if let Ok(direct) = self.map_path(desktop_workspace_id, map_id_or_wish_id) {
            if let Ok(bytes) = fs::read(&direct) {
                let map: KnowledgeMap = serde_json::from_slice(&bytes)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                return Ok(Some(map));
            }
        }
        let wishes = self.list_wishes(desktop_workspace_id)?;
        if let Some(map_id) = wishes
            .iter()
            .find(|w| w.id == map_id_or_wish_id)
            .and_then(|w| w.map_id.as_deref())
        {
            if let Ok(path) = self.map_path(desktop_workspace_id, map_id) {
                if let Ok(bytes) = fs::read(&path) {
                    let map: KnowledgeMap = serde_json::from_slice(&bytes)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                    return Ok(Some(map));
                }
            }
        }
        Ok(None)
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
            if let Ok(bytes) = fs::read(&path) {
                if let Ok(map) = serde_json::from_slice::<KnowledgeMap>(&bytes) {
                    out.push(map);
                }
            }
        }
        Ok(out)
    }

    pub fn save_map(&self, desktop_workspace_id: &str, map: &KnowledgeMap) -> io::Result<()> {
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
        let mut wishes = self
            .list_wishes(desktop_workspace_id)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        let wish = wishes
            .iter_mut()
            .find(|w| w.id == wish_id)
            .ok_or_else(|| MapError::new("wish.not_found", wish_id, "Create the wish first"))?;
        if let Some(existing) = &wish.map_id {
            return Err(MapError::new(
                "map.already_exists",
                format!("wish `{wish_id}` already has map `{existing}`"),
                format!("Use `norma brain map patch {existing}` instead"),
            ));
        }
        let map_id = format!("map-{}", uuid::Uuid::new_v4().simple());
        let (map, receipt) = create_map(
            map_id.clone(),
            wish_id,
            payload,
            catalog,
            now_ms(),
            anchor_seq,
        )?;
        self.save_map(desktop_workspace_id, &map)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        wish.map_id = Some(map_id);
        wish.updated_at_ms = map.updated_at_ms;
        self.save_wishes(desktop_workspace_id, &wishes)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        Ok((map, receipt))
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
        let mut map = self.require_map(desktop_workspace_id, map_id)?;
        let receipt = apply_patch(
            &mut map,
            expected_revision,
            ops,
            catalog,
            now_ms(),
            anchor_seq,
        )?;
        self.save_map(desktop_workspace_id, &map)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        Ok((map, receipt))
    }

    pub fn expand_knowledge_map_fog(
        &self,
        req: ExpandFogRequest<'_>,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        let mut map = self.require_map(req.desktop_workspace_id, req.map_id)?;
        let receipt = expand_fog(
            &mut map,
            req.expected_revision,
            req.fog_node_id,
            req.payload,
            req.catalog,
            now_ms(),
            req.anchor_seq,
        )?;
        self.save_map(req.desktop_workspace_id, &map)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        Ok((map, receipt))
    }

    pub fn ai_set_node_status(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        update: NodeStatusUpdate,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        let mut map = self.require_map(desktop_workspace_id, map_id)?;
        let receipt = set_node_status(&mut map, update)?;
        self.save_map(desktop_workspace_id, &map)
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
        let mut map = self.require_map(desktop_workspace_id, map_id)?;
        let receipt = user_complete_node(&mut map, node_id, summary, now_ms())?;
        self.save_map(desktop_workspace_id, &map)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        Ok((map, receipt))
    }

    pub fn user_exclude_map_node(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        node_id: &str,
        reason: Option<String>,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        let mut map = self.require_map(desktop_workspace_id, map_id)?;
        let receipt = user_exclude_node(&mut map, node_id, reason, now_ms())?;
        self.save_map(desktop_workspace_id, &map)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        Ok((map, receipt))
    }

    pub fn user_restore_map_node(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        node_id: &str,
    ) -> Result<(KnowledgeMap, MapReceipt), MapError> {
        let mut map = self.require_map(desktop_workspace_id, map_id)?;
        let receipt = user_restore_node(&mut map, node_id, now_ms())?;
        self.save_map(desktop_workspace_id, &map)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?;
        Ok((map, receipt))
    }

    fn require_map(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
    ) -> Result<KnowledgeMap, MapError> {
        self.load_map(desktop_workspace_id, map_id)
            .map_err(|e| MapError::new("map.io_error", e.to_string(), "Retry later"))?
            .ok_or_else(|| {
                MapError::new(
                    "map.not_found",
                    format!("knowledge map `{map_id}` not found"),
                    "Call `norma brain wish list` or `norma brain map create`",
                )
            })
    }
}
