use super::{
    agent_name_metadata,
    peer_catalog::{
        load_active_ids, load_active_ids_or_warn, load_peer_snapshots, normalize_path,
        query_definition_metas, read_definition_metas_readonly, read_workspace_catalog,
        DefinitionMeta, PeerSnapshot,
    },
    AgentDefinition, AgentDefinitionStore,
};
use crate::{
    current_unix_timestamp, migrations::open_project_connection, StorageError, StorageResult,
};
use agent::{AgentName, AgentNameRegistry};
use rusqlite::{params, TransactionBehavior};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

/// Desktop definitions live in one database per project, but names are unique per workspace.
#[derive(Clone, Debug)]
pub(super) struct WorkspacePeers {
    app_db: PathBuf,
    project_key: PathBuf,
}

struct RenameLog {
    meta: DefinitionMeta,
    new_name: String,
    conflict_db: PathBuf,
}

pub(super) fn lock_guard(lock: Option<&Mutex<()>>) -> Option<MutexGuard<'_, ()>> {
    lock.map(|mutex| mutex.lock().unwrap_or_else(PoisonError::into_inner))
}

fn app_db_lock(app_db: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>> = OnceLock::new();
    let key = normalize_path(app_db);
    let mut map = LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
        return existing;
    }
    map.retain(|_, weak| weak.strong_count() > 0);
    let created = Arc::new(Mutex::new(()));
    map.insert(key, Arc::downgrade(&created));
    created
}

impl AgentDefinitionStore {
    pub fn with_workspace_peers(mut self, app_db: &Path, project_key: &Path) -> Self {
        self.workspace_peers = Some(WorkspacePeers {
            app_db: app_db.to_owned(),
            project_key: project_key.to_owned(),
        });
        self
    }

    pub(super) fn workspace_lock(&self) -> Option<Arc<Mutex<()>>> {
        self.workspace_peers
            .as_ref()
            .map(|peers| app_db_lock(&peers.app_db))
    }

    /// Names taken in this project and in every project sharing a desktop workspace with it.
    pub fn occupied_names(&self) -> StorageResult<Vec<String>> {
        let mut names: Vec<String> = self.list()?.into_iter().map(|d| d.name).collect();
        let Some(peers) = &self.workspace_peers else {
            return Ok(names);
        };
        let data_dir = app_data_dir(&peers.app_db)?;
        let catalog = read_workspace_catalog(&peers.app_db, &peers.project_key)?;
        for peer in load_peer_snapshots(data_dir, &catalog.peer_keys, &HashMap::new()) {
            names.extend(peer.rows.into_iter().map(|row| row.name));
        }
        Ok(names)
    }

    pub(super) fn reject_peer_conflict(&self, requested: &str) -> StorageResult<()> {
        let Some(peers) = &self.workspace_peers else {
            return Ok(());
        };
        let data_dir = app_data_dir(&peers.app_db)?;
        let catalog = read_workspace_catalog(&peers.app_db, &peers.project_key)?;
        let keys = name_keys(requested);
        for peer in load_peer_snapshots(data_dir, &catalog.peer_keys, &HashMap::new()) {
            if let Some(existing) = peer
                .rows
                .into_iter()
                .find(|row| name_keys(&row.name).iter().any(|key| keys.contains(key)))
            {
                return Err(StorageError::AgentNameConflict {
                    requested: requested.to_string(),
                    existing: existing.name,
                });
            }
        }
        Ok(())
    }

    /// Load-time repair for names duplicated before workspace-wide checks existed.
    /// Keeps the highest-ranked definition (active canvas card > enabled > workflow description >
    /// explicit origin > earlier created_at > normalized database path). Within this project,
    /// candidates being renamed receive new names in descending rank order so its active cards
    /// claim remaining built-in names before its idle definitions fall back to `AgentA`..`AgentZ`.
    pub fn rename_workspace_duplicates(&self) -> StorageResult<Vec<AgentDefinition>> {
        let Some(peers_cfg) = self.workspace_peers.clone() else {
            return Ok(Vec::new());
        };
        let data_dir = app_data_dir(&peers_cfg.app_db)?.to_path_buf();
        let self_norm = normalize_path(&self.path);

        // Scan canvases and check the common no-conflict fast path before taking `app_db_lock`
        // so background loading does not stall foreground `create`/`update` calls.
        let initial = read_workspace_catalog(&peers_cfg.app_db, &peers_cfg.project_key)?;
        if initial.peer_keys.is_empty() {
            return Ok(Vec::new());
        }
        // Fail closed on this project's own canvases so an unreadable canvas never exposes a live
        // card as idle and causes it to be renamed.
        let self_active = load_active_ids(
            &peers_cfg.app_db,
            initial.areas_by_key.get(&peers_cfg.project_key),
        )?;
        let mut peer_active_cache = HashMap::new();
        for key in &initial.peer_keys {
            let active =
                load_active_ids_or_warn(&peers_cfg.app_db, initial.areas_by_key.get(key), key);
            peer_active_cache.insert(key.clone(), active);
        }
        let probe_peers = load_peer_snapshots(&data_dir, &initial.peer_keys, &peer_active_cache);
        let probe_self = read_definition_metas_readonly(&self.path, &self_active)?;
        if select_rename_targets(&probe_self, &self_norm, &probe_peers).is_empty() {
            return Ok(Vec::new());
        }

        let lock = app_db_lock(&peers_cfg.app_db);
        let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);

        let catalog = read_workspace_catalog(&peers_cfg.app_db, &peers_cfg.project_key)?;
        for key in &catalog.peer_keys {
            peer_active_cache.entry(key.clone()).or_insert_with(|| {
                load_active_ids_or_warn(&peers_cfg.app_db, catalog.areas_by_key.get(key), key)
            });
        }
        let peers = load_peer_snapshots(&data_dir, &catalog.peer_keys, &peer_active_cache);
        let mut connection = open_project_connection(&self.path)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let self_rows = query_definition_metas(&transaction, &self_active)?;
        let to_rename = select_rename_targets(&self_rows, &self_norm, &peers);
        if to_rename.is_empty() {
            return Ok(Vec::new());
        }

        let pending_logs = apply_renames(&transaction, &self.path, &self_rows, &peers, to_rename)?;
        transaction.commit()?;
        drop(connection);

        let mut renamed = Vec::with_capacity(pending_logs.len());
        for entry in pending_logs {
            tracing::info!(
                definition_id = entry.meta.id,
                old_name = %entry.meta.name,
                new_name = %entry.new_name,
                active = entry.meta.active,
                enabled = entry.meta.enabled,
                has_workflow = entry.meta.has_workflow,
                explicit = entry.meta.explicit,
                db = %self.path.display(),
                conflict_db = %entry.conflict_db.display(),
                "renamed duplicate workspace agent definition"
            );
            renamed.extend(self.get(entry.meta.id)?);
        }
        Ok(renamed)
    }
}

fn app_data_dir(app_db: &Path) -> StorageResult<&Path> {
    app_db
        .parent()
        .ok_or_else(|| StorageError::InvalidAppDatabasePath(app_db.to_owned()))
}

fn select_rename_targets(
    self_rows: &[DefinitionMeta],
    self_norm: &Path,
    peers: &[PeerSnapshot],
) -> Vec<(usize, PathBuf)> {
    let mut to_rename: Vec<(usize, PathBuf)> = self_rows
        .iter()
        .enumerate()
        .filter_map(|(idx, meta)| {
            let keys = name_keys(&meta.name);
            let self_rank = meta.rank(self_norm);
            let winner = peers
                .iter()
                .filter(|peer| peer.rankable)
                .flat_map(|peer| peer.rows.iter().map(move |row| (row, peer.path.as_path())))
                .filter(|(row, path)| {
                    name_keys(&row.name).iter().any(|key| keys.contains(key))
                        && row.rank(path) > self_rank
                })
                .max_by_key(|(row, path)| row.rank(path))
                .map(|(_, path)| path.to_path_buf())?;
            Some((idx, winner))
        })
        .collect();
    to_rename.sort_by(|(a, _), (b, _)| {
        self_rows[*b]
            .rank(self_norm)
            .cmp(&self_rows[*a].rank(self_norm))
            .then_with(|| self_rows[*a].id.cmp(&self_rows[*b].id))
    });
    to_rename
}

fn apply_renames(
    transaction: &rusqlite::Transaction<'_>,
    self_path: &Path,
    self_rows: &[DefinitionMeta],
    peers: &[PeerSnapshot],
    to_rename: Vec<(usize, PathBuf)>,
) -> StorageResult<Vec<RenameLog>> {
    let mut valid_occupied = Vec::new();
    for (source_path, rows) in peers
        .iter()
        .map(|peer| (peer.path.as_path(), peer.rows.as_slice()))
        .chain(std::iter::once((self_path, self_rows)))
    {
        for row in rows {
            if AgentName::parse(&row.name).is_ok() {
                valid_occupied.push(row.name.clone());
            } else {
                tracing::warn!(
                    definition_id = row.id,
                    invalid_name = %row.name,
                    db = %source_path.display(),
                    "ignoring invalid legacy agent name while building workspace registry"
                );
            }
        }
    }
    let now = current_unix_timestamp()?;
    let mut logs = Vec::with_capacity(to_rename.len());
    for (idx, conflict_db) in to_rename {
        let meta = &self_rows[idx];
        let Some(next) = AgentNameRegistry::from_names(&valid_occupied)
            .ok()
            .and_then(|registry| registry.next_available_name())
        else {
            tracing::warn!(
                definition_id = meta.id,
                old_name = %meta.name,
                db = %self_path.display(),
                "exhausted fallback workspace agent names during deduplication"
            );
            break;
        };
        let (name_key, speech_alias) = agent_name_metadata(&next)?;
        let changed = transaction.execute(
            "UPDATE agent_definitions SET name = ?1, name_key = ?2, speech_alias = ?3, \
             updated_at_unix = ?4 WHERE id = ?5",
            params![next, name_key, speech_alias, now, meta.id],
        )?;
        if changed == 0 {
            continue;
        }
        valid_occupied.push(next.clone());
        logs.push(RenameLog {
            meta: meta.clone(),
            new_name: next,
            conflict_db,
        });
    }
    Ok(logs)
}

fn name_keys(name: &str) -> Vec<String> {
    agent_name_metadata(name)
        .map(|(key, alias)| std::iter::once(key).chain(alias).collect())
        .unwrap_or_default()
}
