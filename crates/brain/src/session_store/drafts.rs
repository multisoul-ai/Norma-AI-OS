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
    pub images: BTreeMap<String, Vec<String>>,
    pub pending: Vec<(QueuedUserInput, WorkspaceStaffPreferences)>,
}

impl WorkspaceSessionStore {
    pub fn load_drafts(&self, ws: &str, session: &str) -> io::Result<Drafts> {
        let mut saved = self.read_drafts(ws, session)?;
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
