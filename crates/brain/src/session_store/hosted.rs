//! 托管图所有写入都复用工作空间锁。文件锁只用于隔离试点数据目录。
use super::{now_ms, WorkspaceSessionStore};
use crate::knowledge_map::{
    hosted::{error, validate, MANAGED, STALE},
    MapError,
};
use norma::protocol::{HostControl, KnowledgeMap};
use std::{
    collections::HashMap,
    fs::File,
    io,
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

fn io_error(_: io::Error) -> MapError {
    error("map.io_error")
}

impl WorkspaceSessionStore {
    pub(super) fn pilot_enabled(&self) -> bool {
        cfg!(debug_assertions)
            && std::env::var("NORMA_HOST_SCHEDULER_V1").as_deref() == Ok("1")
            && self.isolated_root()
    }

    fn isolated_root(&self) -> bool {
        let Some(root) = std::env::var_os("NORMA_TEST_DATA_ROOT").map(PathBuf::from) else {
            return false;
        };
        root.is_absolute()
            && root.parent().is_some()
            && self
                .root
                .canonicalize()
                .is_ok_and(|p| root.canonicalize().is_ok_and(|r| p.starts_with(r)))
    }

    pub(super) fn ensure_host_owner(&self) -> io::Result<()> {
        if !self.isolated_root() {
            return Err(io::Error::other(MANAGED));
        }
        static OWNERS: OnceLock<Mutex<HashMap<PathBuf, File>>> = OnceLock::new();
        let mut owners = OWNERS
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let std::collections::hash_map::Entry::Vacant(entry) =
            owners.entry(self.root.canonicalize()?)
        {
            let f = File::options()
                .create(true)
                .append(true)
                .open(self.root.join(".host-scheduler.lock"))?;
            f.try_lock().map_err(io::Error::other)?;
            entry.insert(f);
        }
        Ok(())
    }

    /// 兼容旧卡片的覆盖写。拒绝新旧两种方向的跨模式替换。
    pub fn save_map(&self, ws: &str, map: &KnowledgeMap) -> io::Result<()> {
        let lock = self.lock_workspace(ws);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if map.host_schedule.is_some()
            || self
                .read_map_direct_unlocked(ws, &map.id)?
                .is_some_and(|m| m.host_schedule.is_some())
        {
            return Err(io::Error::other(MANAGED));
        }
        self.write_map_locked(ws, map)
    }

    pub(super) fn install_host_config(
        &self,
        ws: &str,
        mut map: KnowledgeMap,
        requested: &KnowledgeMap,
    ) -> Result<KnowledgeMap, MapError> {
        let state = validate(&map)?;
        if map.wish_id != requested.wish_id
            || map.destination_summary != requested.destination_summary
            || map.revision != requested.revision
            || matches!(
                state.control,
                HostControl::Accepted | HostControl::Cancelled
            )
        {
            return Err(error(STALE));
        }
        let cfg = requested
            .worker_config
            .as_ref()
            .ok_or_else(|| error(MANAGED))?;
        let grant = cfg
            .grant
            .as_ref()
            .filter(|g| !g.project_roots.is_empty())
            .ok_or_else(|| error(MANAGED))?;
        if !requested.execution_approved
            || (state.control == HostControl::Unapproved
                && grant.confirmed_goal != map.destination_summary)
        {
            return Err(error(MANAGED));
        }
        if map.worker_config == requested.worker_config && map.execution_approved {
            return Ok(map);
        }
        if let Some(old) = map
            .worker_config
            .as_ref()
            .and_then(|cfg| cfg.grant.as_ref())
        {
            if old != grant && grant.confirmed_at_ms <= old.confirmed_at_ms {
                return Err(error(STALE));
            }
        }
        if state.control == HostControl::Unapproved {
            map.host_schedule.as_mut().unwrap().control = HostControl::Enabled;
        } else if state.attempt.is_some() {
            crate::knowledge_map::hosted::interrupt(
                &mut map,
                crate::knowledge_map::hosted::INTERRUPTED,
                HostControl::Paused,
            );
        }
        map.worker_config = Some(cfg.clone());
        map.default_agent = requested.default_agent.clone();
        map.execution_approved = true;
        map.revision += 1;
        map.updated_at_ms = now_ms();
        self.write_map_locked(ws, &map).map_err(io_error)?;
        Ok(map)
    }

    pub fn host_transition(
        &self,
        ws: &str,
        expected: &KnowledgeMap,
        valid: impl Fn() -> bool,
        change: impl FnOnce(&mut KnowledgeMap) -> Result<(), MapError>,
    ) -> Result<KnowledgeMap, MapError> {
        self.commit_host_result(ws, expected, "", "", valid, change)
            .map(|(map, _)| map)
    }

    /// 对同键回包先查回执，再验证图是否仍与本轮派发一致。重交不发布新快照。
    pub fn commit_host_result(
        &self,
        ws: &str,
        expected: &KnowledgeMap,
        kind: &str,
        body: &str,
        valid: impl Fn() -> bool,
        change: impl FnOnce(&mut KnowledgeMap) -> Result<(), MapError>,
    ) -> Result<(KnowledgeMap, Option<norma::protocol::HostReceipt>), MapError> {
        let lock = self.lock_workspace(ws);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.require_active_map_unlocked(ws, &expected.id)?;
        validate(&map)?;
        if !valid() || map.wish_id != expected.wish_id {
            return Err(error(STALE));
        }
        if !kind.is_empty() {
            let a = validate(expected)?
                .attempt
                .as_ref()
                .ok_or_else(|| error(STALE))?;
            let key = match kind {
                "turn" => &a.turn_id,
                "review" => a.review_id.as_ref().ok_or_else(|| error(STALE))?,
                _ => return Err(error(STALE)),
            };
            if let Some(r) =
                crate::knowledge_map::hosted::duplicate(&map, kind, &a.node_id, &a.id, key, body)?
            {
                return Ok((map, Some(r)));
            }
        }
        if &map != expected {
            return Err(error(STALE));
        }
        change(&mut map)?;
        if map == *expected {
            return Ok((map, None));
        }
        map.revision += 1;
        map.updated_at_ms = now_ms();
        if !valid() {
            return Err(error(STALE));
        }
        self.write_map_locked(ws, &map).map_err(io_error)?;
        Ok((map, None))
    }

    pub(super) fn cancel_hosted_wish(&self, ws: &str, id: &str, wish: &str) -> io::Result<()> {
        let Some(mut map) = self.read_map_direct_unlocked(ws, id)? else {
            return Ok(());
        };
        if map.host_schedule.is_none() {
            return Ok(());
        }
        let state = validate(&map).map_err(|_| io::Error::other(MANAGED))?;
        if map.wish_id != wish {
            return Err(io::Error::other(STALE));
        }
        if matches!(
            state.control,
            HostControl::Accepted | HostControl::Cancelled
        ) {
            return Ok(());
        }
        crate::knowledge_map::hosted::interrupt(
            &mut map,
            crate::lane::map_worker_continuation::PAUSE_REASON_USER,
            HostControl::Cancelled,
        );
        map.revision += 1;
        map.updated_at_ms = now_ms();
        self.write_map_locked(ws, &map)
    }

    pub fn permission_history(&self, ws: &str, id: &str, fingerprint: &str, denied: bool) -> bool {
        let key = format!("denied:{fingerprint}");
        if denied {
            return self.claim_worker_effect(ws, id, &key).is_ok();
        }
        self.worker_effect_path(ws, id, &key)
            .is_ok_and(|p| matches!(p.try_exists(), Ok(false)))
    }
}
