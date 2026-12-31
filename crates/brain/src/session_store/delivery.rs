use super::{now_ms, WorkspaceSessionStore};
use crate::knowledge_map::{delivery, hosted, MapError};
use norma::protocol::{KnowledgeMap, NodeStatus, WishStatus};
use std::{collections::BTreeMap, path::PathBuf};

fn stale() -> MapError {
    hosted::error(hosted::STALE)
}
fn io(_: std::io::Error) -> MapError {
    hosted::error("map.io_error")
}

impl WorkspaceSessionStore {
    /// The map is written before the wish. Repair only a newer committed version
    /// or an explicit unfinished rework; never resurrect an archived wish.
    pub fn recover_delivery_status(&self, ws: &str) -> std::io::Result<()> {
        let lock = self.lock_workspace(ws);
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut wishes = self.read_wishes_unlocked(ws)?;
        let mut changed = false;
        for map in self.list_maps(ws)? {
            let Some(wish) = wishes.iter_mut().find(|w| {
                w.id == map.wish_id
                    && w.map_id.as_ref() == Some(&map.id)
                    && w.status != WishStatus::Archived
                    && w.updated_at_ms < map.updated_at_ms
            }) else {
                continue;
            };
            let Some(version) = map.delivery.versions.last() else {
                continue;
            };
            let status = if version.revision == map.revision {
                WishStatus::Done
            } else if map.delivery.target.is_some() {
                WishStatus::Open
            } else {
                continue;
            };
            if wish.status != status {
                wish.status = status;
                wish.updated_at_ms = map.updated_at_ms;
                changed = true;
            }
        }
        if changed {
            self.write_wishes_unlocked(ws, &wishes)?;
            *guard = guard.saturating_add(1);
        }
        Ok(())
    }

    /// Serialize a user change or review with node transitions and reject stale receipts.
    pub fn change_delivery(
        &self,
        ws: &str,
        expected: &KnowledgeMap,
        valid: impl Fn() -> bool,
        change: impl FnOnce(&mut KnowledgeMap) -> Result<(), MapError>,
    ) -> Result<KnowledgeMap, MapError> {
        let lock = self.lock_workspace(ws);
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.require_active_map_unlocked(ws, &expected.id)?;
        if map != *expected || !valid() {
            return Err(stale());
        }
        let mut wishes = self.read_wishes_unlocked(ws).map_err(io)?;
        let wish = wishes
            .iter_mut()
            .find(|w| w.id == map.wish_id && w.map_id.as_ref() == Some(&map.id))
            .ok_or_else(stale)?;
        change(&mut map)?;
        if !valid() {
            return Err(stale());
        }
        if map != *expected {
            map.updated_at_ms = now_ms().max(wish.updated_at_ms.saturating_add(1));
            self.write_map_locked(ws, &map).map_err(io)?;
        }
        let status = if map
            .delivery
            .versions
            .last()
            .is_some_and(|v| v.revision == map.revision)
        {
            WishStatus::Done
        } else if map.delivery.target.is_some() {
            WishStatus::Open
        } else {
            wish.status
        };
        if wish.status != status {
            wish.status = status;
            wish.updated_at_ms = map.updated_at_ms;
            self.write_wishes_unlocked(ws, &wishes).map_err(io)?;
            *guard = guard.saturating_add(1);
        }
        Ok(map)
    }

    pub fn submit_requirement(
        &self,
        ws: &str,
        expected: &KnowledgeMap,
        node: &str,
        id: &str,
        text: &str,
        rework: bool,
    ) -> Result<KnowledgeMap, MapError> {
        self.change_delivery(
            ws,
            expected,
            || true,
            |map| delivery::request(map, id, node, text, rework),
        )
    }

    /// A ready node has not consumed anything yet. Bind acknowledgement to
    /// the exact worker transition and revision, under the workspace lock.
    pub fn apply_worker_receipt(
        &self,
        ws: &str,
        id: &str,
        update: crate::knowledge_map::NodeStatusUpdate,
        run: &str,
        current: impl Fn() -> bool,
    ) -> Result<(KnowledgeMap, crate::knowledge_map::MapReceipt), MapError> {
        let lock = self.lock_workspace(ws);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.require_active_map_unlocked(ws, id)?;
        let node = update.node_id.clone();
        if !current()
            || !map.execution_approved
            || map.delivery.blocked.is_some()
            || map
                .delivery
                .target
                .as_ref()
                .is_some_and(|target| *target != node)
            || map
                .nodes
                .iter()
                .any(|n| n.id == node && matches!(n.status, NodeStatus::Done | NodeStatus::Pending))
        {
            return Err(stale());
        }
        let received = matches!(update.status, NodeStatus::Running | NodeStatus::Done);
        let receipt = crate::knowledge_map::set_node_status_as_worker(&mut map, update)?;
        if received {
            delivery::acknowledge(&mut map.delivery, &node, run);
        }
        if !current() {
            return Err(stale());
        }
        self.write_map_locked(ws, &map).map_err(io)?;
        Ok((map, receipt))
    }
}

/// Freeze small UTF-8 deliverables for review and history. Never resolve ambiguous roots or symlinks.
pub fn evidence(map: &KnowledgeMap, roots: &[PathBuf]) -> Option<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    let mut bytes = 0;
    for item in map
        .nodes
        .iter()
        .filter(|n| n.status == NodeStatus::Done)
        .flat_map(|n| &n.artifact_refs)
    {
        let [root] = roots else { return None };
        let root = root.canonicalize().ok()?;
        let path = root.join(item);
        let canonical = path.canonicalize().ok()?;
        if canonical != path || !path.starts_with(&root) {
            return None;
        }
        let meta = std::fs::metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > 65536 {
            return None;
        }
        bytes += meta.len();
        if bytes > 262144 {
            return None;
        }
        files.insert(item.clone(), std::fs::read_to_string(path).ok()?);
    }
    if let Some(target) = &map.delivery.target {
        let prior = map.delivery.rework_baseline()?;
        for sibling in prior.nodes.iter().filter(|n| {
            &n.id != target && n.id != map.destination_id && n.status == NodeStatus::Done
        }) {
            let current = map.nodes.iter().find(|n| n.id == sibling.id)?;
            if current != sibling
                || sibling.artifact_refs.iter().any(|path| {
                    !prior.files.contains_key(path) || files.get(path) != prior.files.get(path)
                })
            {
                return None;
            }
        }
    }
    Some(files)
}
