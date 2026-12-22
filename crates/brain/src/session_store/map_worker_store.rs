//! 推进图唯一 ACP Worker 的独立运行态（`.worker.json`）与轨迹（`.trace.jsonl`）持久化。
//! 与 `maps/<map_id>.json` 完全分离，避免高频状态更新触发 `KnowledgeMap.revision` 冲突。

use super::{is_safe_map_id, now_ms, WorkspaceSessionStore};
use crate::knowledge_map::reconcile_orphaned_running_nodes;
use norma::protocol::{KnowledgeMap, MapWorkerRun, MapWorkerStatus, MapWorkerTraceEntry};
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;

/// 单张推进图落盘轨迹最多保留 400 条，超限时仅保留尾部最新记录。
pub const MAX_PERSISTED_WORKER_TRACES: usize = 400;

impl WorkspaceSessionStore {
    fn worker_run_path(&self, desktop_workspace_id: &str, map_id: &str) -> io::Result<PathBuf> {
        if !is_safe_map_id(map_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid map_id",
            ));
        }
        Ok(self
            .workspace_dir(desktop_workspace_id)
            .join("maps")
            .join(format!("{map_id}.worker.json")))
    }

    fn worker_trace_path(&self, desktop_workspace_id: &str, map_id: &str) -> io::Result<PathBuf> {
        if !is_safe_map_id(map_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid map_id",
            ));
        }
        Ok(self
            .workspace_dir(desktop_workspace_id)
            .join("maps")
            .join(format!("{map_id}.trace.jsonl")))
    }

    /// 停止与后台保存共用工作空间锁。等待锁期间已被替换的实例不得再写入。
    pub fn save_current_worker_run(
        &self,
        ws: &str,
        run: &MapWorkerRun,
        current: impl FnOnce() -> bool,
    ) -> io::Result<bool> {
        let lock = self.lock_workspace(ws);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !current() {
            return Ok(false);
        }
        self.save_worker_run(ws, run)?;
        Ok(true)
    }

    /// 原子写入 `maps/<map_id>.worker.json`；绝不修改 `maps/<map_id>.json` 或推进图 `revision`。
    pub fn save_worker_run(
        &self,
        desktop_workspace_id: &str,
        run: &MapWorkerRun,
    ) -> io::Result<()> {
        let path = self.worker_run_path(desktop_workspace_id, &run.map_id)?;
        let bytes = serde_json::to_vec_pretty(run)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        crate::persistence::atomic_write(&path, &bytes)
    }

    pub(super) fn worker_effect_path(
        &self,
        ws: &str,
        map_id: &str,
        key: &str,
    ) -> io::Result<PathBuf> {
        use sha2::{Digest, Sha256};
        Ok(self
            .worker_run_path(ws, map_id)?
            .with_extension("effects")
            .join(format!("{:x}", Sha256::digest(key))))
    }

    /// 在回传执行许可前原子占位。崩溃后写入结果未知也不能自动重放。
    pub fn claim_worker_effect(&self, ws: &str, map_id: &str, key: &str) -> io::Result<bool> {
        let path = self.worker_effect_path(ws, map_id, key)?;
        fs::create_dir_all(path.parent().unwrap())?;
        match OpenOptions::new().create_new(true).write(true).open(path) {
            Ok(file) => {
                file.sync_all()?;
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn load_worker_run(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
    ) -> io::Result<Option<MapWorkerRun>> {
        let path = self.worker_run_path(desktop_workspace_id, map_id)?;
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn list_worker_runs(&self, desktop_workspace_id: &str) -> io::Result<Vec<MapWorkerRun>> {
        let dir = self.workspace_dir(desktop_workspace_id).join("maps");
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !name.ends_with(".worker.json") {
                continue;
            }
            if let Ok(bytes) = fs::read(&path) {
                if let Ok(run) = serde_json::from_slice::<MapWorkerRun>(&bytes) {
                    out.push(run);
                }
            }
        }
        Ok(out)
    }

    /// 向 `maps/<map_id>.trace.jsonl` 追加单条轨迹，并在行数超限时按尾部截断避免无限增长。
    pub fn append_worker_trace(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        entry: &MapWorkerTraceEntry,
    ) -> io::Result<()> {
        let path = self.worker_trace_path(desktop_workspace_id, map_id)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut line = serde_json::to_string(entry)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        line.push('\n');
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        file.write_all(line.as_bytes())?;
        drop(file);
        trim_trace_file_if_needed(&path, MAX_PERSISTED_WORKER_TRACES)
    }

    /// 读取最近 `limit` 条轨迹供推进图执行流抽屉回看。
    pub fn read_worker_traces(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        limit: usize,
    ) -> io::Result<Vec<MapWorkerTraceEntry>> {
        let path = self.worker_trace_path(desktop_workspace_id, map_id)?;
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut items = Vec::new();
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<MapWorkerTraceEntry>(trimmed) {
                items.push(entry);
            }
        }
        if items.len() > limit {
            items = items.split_off(items.len() - limit);
        }
        Ok(items)
    }

    /// 启动自愈：无活跃进程认领的孤儿 `Running` 节点退回就绪态，活跃 `.worker.json` 收口为中断失败。
    pub fn reconcile_orphaned_running_maps(
        &self,
        desktop_workspace_id: &str,
        active_map_ids: &BTreeSet<String>,
    ) -> io::Result<(Vec<KnowledgeMap>, Vec<MapWorkerRun>)> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let ts = now_ms();
        let mut maps = self.list_maps(desktop_workspace_id)?;
        for map in &mut maps {
            if active_map_ids.contains(&map.id) {
                continue;
            }
            if !reconcile_orphaned_running_nodes(map, ts).is_empty() {
                self.write_map_locked(desktop_workspace_id, map)?;
            }
        }
        let mut runs = self.list_worker_runs(desktop_workspace_id)?;
        for run in &mut runs {
            if active_map_ids.contains(&run.map_id) {
                continue;
            }
            if run.status.is_active() {
                run.status = MapWorkerStatus::Failed;
                run.last_activity_ms = ts;
                run.last_error = Some("staff.map_worker.interrupted_on_restart".to_owned());
                self.save_worker_run(desktop_workspace_id, run)?;
            }
        }
        Ok((maps, runs))
    }
}

fn trim_trace_file_if_needed(path: &PathBuf, max_lines: usize) -> io::Result<()> {
    let content = fs::read_to_string(path)?;
    let lines: Vec<&str> = content.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() <= max_lines + 64 {
        return Ok(());
    }
    let kept = &lines[lines.len() - max_lines..];
    let mut out = kept.join("\n");
    out.push('\n');
    crate::persistence::atomic_write(path, out.as_bytes())
}
