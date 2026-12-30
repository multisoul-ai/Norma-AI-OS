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
            map.updated_at_ms = now_ms();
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

    pub fn claim_requirements(
        &self,
        ws: &str,
        expected: &KnowledgeMap,
        run: &str,
    ) -> Result<KnowledgeMap, MapError> {
        self.change_delivery(
            ws,
            expected,
            || true,
            |map| {
                if !map.execution_approved {
                    return Err(stale());
                }
                let mut changed = false;
                for req in &mut map.delivery.changes {
                    if req.received.is_none()
                        && map.nodes.iter().any(|n| {
                            n.id == req.node
                                && matches!(n.status, NodeStatus::Ready | NodeStatus::Running)
                        })
                    {
                        req.received = Some(run.into());
                        changed = true;
                    }
                }
                if changed {
                    map.revision += 1;
                }
                Ok(())
            },
        )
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
    Some(files)
}
