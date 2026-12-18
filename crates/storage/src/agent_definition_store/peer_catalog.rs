use super::{encode_agent_definition_origin, AgentDefinitionOrigin};
use crate::{
    migrations::open_project_connection,
    project_store::{desktop_canvas_path, desktop_definitions_path},
    StorageError, StorageResult,
};
use canvas::{CanvasNodeKind, DocumentSnapshot};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

const PEER_READ_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Clone)]
pub(super) struct DefinitionMeta {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) active: bool,
    pub(super) enabled: bool,
    pub(super) has_workflow: bool,
    pub(super) explicit: bool,
    pub(super) created_at: i64,
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct KeepRank<'a> {
    pub(super) active: bool,
    pub(super) enabled: bool,
    pub(super) has_workflow: bool,
    pub(super) explicit: bool,
    pub(super) created_at: Reverse<i64>,
    pub(super) path: Reverse<&'a Path>,
}

impl DefinitionMeta {
    pub(super) fn rank<'a>(&self, path: &'a Path) -> KeepRank<'a> {
        KeepRank {
            active: self.active,
            enabled: self.enabled,
            has_workflow: self.has_workflow,
            explicit: self.explicit,
            created_at: Reverse(self.created_at),
            path: Reverse(path),
        }
    }
}

pub(super) struct PeerSnapshot {
    pub(super) path: PathBuf,
    pub(super) rows: Vec<DefinitionMeta>,
    /// `false` when a sibling canvas is unreadable; names stay in `occupied`, while rank
    /// comparisons against this peer are deferred rather than misclassifying live cards.
    pub(super) rankable: bool,
}

pub(super) struct WorkspaceCatalog {
    pub(super) peer_keys: Vec<PathBuf>,
    pub(super) areas_by_key: HashMap<PathBuf, Vec<(String, String)>>,
}

/// Resolves symlinks on the deepest existing ancestor so callers referencing the same
/// not-yet-created path (e.g. `/var/...` vs `/private/var/...`) agree on one key.
pub(super) fn normalize_path(path: &Path) -> PathBuf {
    let mut suffix = Vec::new();
    for ancestor in path.ancestors() {
        if let Ok(mut resolved) = std::fs::canonicalize(ancestor) {
            for part in suffix.into_iter().rev() {
                resolved.push(part);
            }
            return resolved;
        }
        if let Some(name) = ancestor.file_name() {
            suffix.push(name.to_os_string());
        }
    }
    path.to_path_buf()
}

fn open_readonly(path: &Path) -> StorageResult<Connection> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(PEER_READ_TIMEOUT)?;
    Ok(connection)
}

fn is_missing_schema(error: &rusqlite::Error, keyword: &str) -> bool {
    matches!(error, rusqlite::Error::SqliteFailure(_, Some(msg)) if msg.contains(keyword))
}

pub(super) fn read_workspace_catalog(
    app_db: &Path,
    project_key: &Path,
) -> StorageResult<WorkspaceCatalog> {
    let empty = || WorkspaceCatalog {
        peer_keys: Vec::new(),
        areas_by_key: HashMap::new(),
    };
    if !app_db.is_file() {
        return Ok(empty());
    }
    let connection = open_readonly(app_db)?;
    let self_key = project_key.to_string_lossy();
    let peer_keys = match connection.prepare(
        "SELECT DISTINCT project_key FROM desktop_project_areas \
         WHERE project_key != ?1 AND desktop_workspace_id IN \
         (SELECT desktop_workspace_id FROM desktop_project_areas WHERE project_key = ?1)",
    ) {
        Ok(mut statement) => statement
            .query_map([self_key.as_ref()], |row| row.get::<_, String>(0))?
            .map(|row| row.map(PathBuf::from))
            .collect::<Result<Vec<_>, _>>()?,
        Err(error) if is_missing_schema(&error, "no such table") => return Ok(empty()),
        Err(error) => return Err(error.into()),
    };
    let mut areas_by_key: HashMap<PathBuf, Vec<(String, String)>> = HashMap::new();
    let mut area_stmt = connection.prepare(
        "SELECT project_key, desktop_workspace_id, id FROM desktop_project_areas \
         WHERE project_key = ?1 OR project_key IN ( \
             SELECT DISTINCT project_key FROM desktop_project_areas \
             WHERE desktop_workspace_id IN \
             (SELECT desktop_workspace_id FROM desktop_project_areas WHERE project_key = ?1) \
         )",
    )?;
    for row in area_stmt.query_map([self_key.as_ref()], |row| {
        Ok((
            PathBuf::from(row.get::<_, String>(0)?),
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })? {
        let (key, workspace_id, area_id) = row?;
        areas_by_key
            .entry(key)
            .or_default()
            .push((workspace_id, area_id));
    }
    Ok(WorkspaceCatalog {
        peer_keys,
        areas_by_key,
    })
}

pub(super) fn load_active_ids(
    app_db: &Path,
    areas: Option<&Vec<(String, String)>>,
) -> StorageResult<HashSet<i64>> {
    let mut active = HashSet::new();
    for (workspace_id, area_id) in areas.into_iter().flatten() {
        let canvas_path = desktop_canvas_path(app_db, workspace_id, area_id)?;
        if canvas_path.is_file() {
            collect_canvas_definition_ids(&canvas_path, &mut active)?;
        }
    }
    Ok(active)
}

pub(super) fn load_active_ids_or_warn(
    app_db: &Path,
    areas: Option<&Vec<(String, String)>>,
    project_key: &Path,
) -> Option<HashSet<i64>> {
    load_active_ids(app_db, areas)
        .map_err(|error| {
            tracing::warn!(
                %error,
                project_key = %project_key.display(),
                "sibling canvas unreadable; deferring duplicate ranking against this project"
            );
        })
        .ok()
}

pub(super) fn load_peer_snapshots(
    app_data_dir: &Path,
    peer_keys: &[PathBuf],
    active_cache: &HashMap<PathBuf, Option<HashSet<i64>>>,
) -> Vec<PeerSnapshot> {
    let empty = HashSet::new();
    peer_keys
        .iter()
        .filter_map(|key| {
            let path = desktop_definitions_path(app_data_dir, key);
            if !path.is_file() {
                return None;
            }
            let cached = active_cache.get(key).and_then(Option::as_ref);
            match read_definition_metas_readonly(&path, cached.unwrap_or(&empty)) {
                Ok(rows) => Some(PeerSnapshot {
                    path: normalize_path(&path),
                    rows,
                    rankable: cached.is_some(),
                }),
                Err(error) => {
                    tracing::warn!(
                        %error,
                        path = %path.display(),
                        "skipping sibling agent definitions"
                    );
                    None
                }
            }
        })
        .collect()
}

pub(super) fn read_definition_metas_readonly(
    path: &Path,
    active_ids: &HashSet<i64>,
) -> StorageResult<Vec<DefinitionMeta>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let connection = open_readonly(path)?;
    match query_definition_metas(&connection, active_ids) {
        Ok(rows) => Ok(rows),
        Err(StorageError::Sqlite(ref error)) if is_missing_schema(error, "no such column") => {
            drop(connection);
            query_definition_metas(&open_project_connection(path)?, active_ids)
        }
        Err(StorageError::Sqlite(ref error)) if is_missing_schema(error, "no such table") => {
            Ok(Vec::new())
        }
        Err(error) => Err(error),
    }
}

pub(super) fn query_definition_metas(
    connection: &Connection,
    active_ids: &HashSet<i64>,
) -> StorageResult<Vec<DefinitionMeta>> {
    let explicit_tag = encode_agent_definition_origin(AgentDefinitionOrigin::Explicit);
    let mut statement = connection.prepare(
        "SELECT id, name, enabled, workflow_description, origin, created_at_unix \
         FROM agent_definitions ORDER BY id",
    )?;
    let rows = statement
        .query_map([], |row| {
            let id: i64 = row.get(0)?;
            let workflow: String = row.get(3)?;
            let origin: String = row.get(4)?;
            Ok(DefinitionMeta {
                id,
                name: row.get(1)?,
                active: active_ids.contains(&id),
                enabled: row.get::<_, i64>(2)? != 0,
                has_workflow: !workflow.trim().is_empty(),
                explicit: origin == explicit_tag,
                created_at: row.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn collect_canvas_definition_ids(canvas_path: &Path, out: &mut HashSet<i64>) -> StorageResult<()> {
    let connection = open_readonly(canvas_path)?;
    let json: Option<String> = match connection
        .query_row(
            "SELECT json FROM canvas_snapshots WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()
    {
        Ok(value) => value,
        Err(error) if is_missing_schema(&error, "no such table") => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let Some(json) = json else {
        return Ok(());
    };
    for node in serde_json::from_str::<DocumentSnapshot>(&json)?.nodes {
        if let CanvasNodeKind::Agent(spec) = node.kind {
            if let Some(definition_id) = spec.definition_id {
                out.insert(definition_id);
            }
        }
    }
    Ok(())
}
