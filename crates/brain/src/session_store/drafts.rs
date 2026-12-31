//! Drafts never enter the conversation until explicitly submitted.
use super::{preferences::WorkspaceStaffPreferences, WorkspaceSessionStore};
use crate::lane::workspace_prompt::QueuedUserInput;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Drafts {
    pub session: String,
    pub generation: u64,
    /// Missing on older installations. An empty ID is an explicit workspace selection.
    #[serde(default)]
    pub focus: Option<String>,
    /// First visible message per recipient. Missing means follow new messages.
    #[serde(default)]
    pub reading: BTreeMap<String, u64>,
    #[serde(default)]
    pub worker_replies: BTreeMap<String, Vec<(String, String)>>,
    pub parents: BTreeMap<String, String>,
    pub children: BTreeMap<String, BTreeMap<String, String>>,
    /// IDs travel with the submitted requirements, including across a crash before UI acknowledgement.
    #[serde(default)]
    pub child_edits: BTreeMap<String, BTreeMap<String, String>>,
    pub images: BTreeMap<String, Vec<String>>,
    pub pending: Vec<(QueuedUserInput, WorkspaceStaffPreferences)>,
}

impl Drafts {
    pub fn child_id(&self, map: &str, node: &str) -> Option<&str> {
        self.child_edits.get(map)?.get(node).map(String::as_str)
    }
    pub fn edit_child(&mut self, map: &str, node: &str, value: String) {
        let values = self.children.entry(map.into()).or_default();
        let ids = self.child_edits.entry(map.into()).or_default();
        if value.is_empty() {
            values.remove(node);
            ids.remove(node);
        } else if values.get(node) != Some(&value) || !ids.contains_key(node) {
            values.insert(node.into(), value);
            ids.insert(node.into(), uuid::Uuid::new_v4().to_string());
        }
    }
}

impl WorkspaceSessionStore {
    pub fn load_drafts(&self, ws: &str, session: &str) -> io::Result<Drafts> {
        let mut saved = self.read_drafts(ws, session)?;
        // The map commit is authoritative even if the last draft snapshot predates the UI callback.
        for (id, edits) in &mut saved.child_edits {
            if edits.is_empty() {
                continue;
            }
            let Some(map) = self.read_map_direct_unlocked(ws, id)? else {
                continue;
            };
            let Some(values) = saved.children.get_mut(id) else {
                continue;
            };
            for receipt in &map.delivery.changes {
                if edits.get(&receipt.node) == Some(&receipt.id) {
                    values.remove(&receipt.node);
                    edits.remove(&receipt.node);
                }
            }
        }
        // A crash after fsync of a message may leave an older queue snapshot.
        // Match only exact receipt IDs, never the text of identical requests.
        if !saved.pending.is_empty() {
            #[derive(Deserialize)]
            struct Receipt {
                request_id: String,
            }
            let dir = self.workspace_dir(ws);
            for index in super::segments::list_segment_indices(&dir)?
                .into_iter()
                .rev()
            {
                let bytes = fs::read(super::segments::segment_path(&dir, index))?;
                for line in bytes.split(|b| *b == b'\n') {
                    if let Ok(receipt) = serde_json::from_slice::<Receipt>(line) {
                        saved
                            .pending
                            .retain(|(q, _)| q.request_id != receipt.request_id);
                    }
                }
                if saved.pending.is_empty() {
                    break;
                }
            }
        }
        Ok(saved)
    }

    fn read_drafts(&self, ws: &str, session: &str) -> io::Result<Drafts> {
        let path = self.workspace_dir(ws).join("drafts.json");
        match fs::read(path) {
            Ok(bytes) => {
                let mut saved: Drafts = serde_json::from_slice(&bytes)?;
                if saved.session == session {
                    for paths in saved.images.values_mut() {
                        paths.retain(|p| {
                            norma::protocol::image_id(p).is_some()
                                && fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
                        });
                    }
                    return Ok(saved);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(Drafts {
            session: session.into(),
            ..Default::default()
        })
    }
    pub fn save_drafts(&self, ws: &str, drafts: &Drafts) -> io::Result<bool> {
        let lock = self.lock_workspace(ws);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.load_or_init_session(ws)?.session_id != drafts.session
            || self.read_drafts(ws, &drafts.session)?.generation >= drafts.generation
        {
            return Ok(false);
        }
        crate::persistence::atomic_write(
            &self.workspace_dir(ws).join("drafts.json"),
            &serde_json::to_vec(drafts)?,
        )?;
        Ok(true)
    }
}
