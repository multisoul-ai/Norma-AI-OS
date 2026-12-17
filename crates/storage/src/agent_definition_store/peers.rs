use super::{agent_name_metadata, AgentDefinition, AgentDefinitionStore};
use crate::{
    current_unix_timestamp,
    migrations::{open_app_connection, open_project_connection},
    project_store::desktop_definitions_path,
    StorageError, StorageResult,
};
use agent::AgentNameRegistry;
use rusqlite::params;
use std::path::{Path, PathBuf};

/// Desktop definitions live in one database per project, but names are unique per workspace.
#[derive(Clone, Debug)]
pub(super) struct WorkspacePeers {
    app_db: PathBuf,
    project_key: PathBuf,
}

impl AgentDefinitionStore {
    pub fn with_workspace_peers(mut self, app_db: &Path, project_key: &Path) -> Self {
        self.workspace_peers = Some(WorkspacePeers {
            app_db: app_db.to_owned(),
            project_key: project_key.to_owned(),
        });
        self
    }

    /// Names taken in this project and in every project sharing a desktop workspace with it.
    pub fn occupied_names(&self) -> StorageResult<Vec<String>> {
        let mut names = Vec::new();
        for store in std::iter::once(self.clone()).chain(self.peer_stores()?) {
            names.extend(store.list()?.into_iter().map(|definition| definition.name));
        }
        Ok(names)
    }

    pub(super) fn reject_peer_conflict(&self, requested: &str) -> StorageResult<()> {
        let keys = name_keys(requested);
        for store in self.peer_stores()? {
            if let Some(existing) = store.list()?.into_iter().find(|existing| {
                name_keys(&existing.name)
                    .iter()
                    .any(|key| keys.contains(key))
            }) {
                return Err(StorageError::AgentNameConflict {
                    requested: requested.to_string(),
                    existing: existing.name,
                });
            }
        }
        Ok(())
    }

    /// Load-time repair for names duplicated before workspace-wide checks existed. Of each
    /// duplicate pair only the newer definition (ties broken by database path) is renamed, so
    /// the result does not depend on which project loads first.
    pub fn rename_workspace_duplicates(&self) -> StorageResult<Vec<AgentDefinition>> {
        let peers = self
            .peer_stores()?
            .into_iter()
            .map(|store| Ok((store.created_names()?, store.path)))
            .collect::<StorageResult<Vec<_>>>()?;
        let mut occupied = self.occupied_names()?;
        let mut renamed = Vec::new();
        for (id, name, created) in self.created_names()? {
            let keys = name_keys(&name);
            let newer = peers.iter().any(|(rows, path)| {
                rows.iter().any(|(_, peer_name, peer_created)| {
                    name_keys(peer_name).iter().any(|key| keys.contains(key))
                        && (*peer_created, path) < (created, &self.path)
                })
            });
            if !newer {
                continue;
            }
            let Some(next) = AgentNameRegistry::from_names(&occupied)
                .ok()
                .and_then(|registry| registry.next_available_name())
            else {
                break;
            };
            let (name_key, speech_alias) = agent_name_metadata(&next)?;
            open_project_connection(&self.path)?.execute(
                "UPDATE agent_definitions SET name = ?1, name_key = ?2, speech_alias = ?3, \
                 updated_at_unix = ?4 WHERE id = ?5",
                params![next, name_key, speech_alias, current_unix_timestamp()?, id],
            )?;
            occupied.push(next);
            renamed.extend(self.get(id)?);
        }
        Ok(renamed)
    }

    fn created_names(&self) -> StorageResult<Vec<(i64, String, i64)>> {
        let connection = open_project_connection(&self.path)?;
        let mut statement = connection
            .prepare("SELECT id, name, created_at_unix FROM agent_definitions ORDER BY id")?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    fn peer_stores(&self) -> StorageResult<Vec<AgentDefinitionStore>> {
        let Some(peers) = &self.workspace_peers else {
            return Ok(Vec::new());
        };
        let app_data_dir = peers
            .app_db
            .parent()
            .ok_or_else(|| StorageError::InvalidAppDatabasePath(peers.app_db.clone()))?;
        let connection = open_app_connection(&peers.app_db)?;
        let mut statement = connection.prepare(
            "SELECT DISTINCT project_key FROM desktop_project_areas \
             WHERE project_key != ?1 AND desktop_workspace_id IN \
             (SELECT desktop_workspace_id FROM desktop_project_areas WHERE project_key = ?1)",
        )?;
        let keys = statement
            .query_map([peers.project_key.to_string_lossy()], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(keys
            .into_iter()
            .map(|key| desktop_definitions_path(app_data_dir, Path::new(&key)))
            .filter(|path| path.is_file())
            .map(AgentDefinitionStore::new)
            // A broken sibling database must not block this project.
            .filter(|store| match store.list() {
                Ok(_) => true,
                Err(error) => {
                    tracing::warn!(%error, path = %store.path.display(), "skipping sibling agent definitions");
                    false
                }
            })
            .collect())
    }
}

fn name_keys(name: &str) -> Vec<String> {
    agent_name_metadata(name)
        .map(|(key, alias)| std::iter::once(key).chain(alias).collect())
        .unwrap_or_default()
}
