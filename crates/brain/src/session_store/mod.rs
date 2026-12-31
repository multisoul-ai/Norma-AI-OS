//! 桌面工作空间级常驻幕僚单会话存储（零 GPUI、零 SQLite）：
//! `~/.norma/brain/workspaces/<ws-hash>/{sandbox/,session.json,messages-NNNN.jsonl,wishes.json,maps/*.json,staff_decisions.jsonl,attachments/}`

pub mod decisions;
pub mod delivery;
pub mod drafts;
mod hosted;
pub mod legacy_archive;
pub mod map_worker_store;
pub mod maps;
pub mod preferences;
pub mod segments;
pub mod wishes;

pub use wishes::{WishListSnapshot, WishStoreError};

use norma::protocol::{
    DecisionRecord, DecisionState, MessageIntent, PolicyRule, StaffProposal, StaffQuestion,
    TaskMessage, Worker,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

fn workspace_lock(dir: &Path) -> Arc<Mutex<u64>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<u64>>>>> = OnceLock::new();
    let table = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = table.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(dir.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(0)))
        .clone()
}

/// 严格校验 `map_id` 为单段安全标识符，禁止 `../`、路径分隔符与点号逃逸（H5）。
pub(crate) fn is_safe_map_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// 幕僚图片附件独立配额（512 MiB），与移动端 `.mobile-images`（256 MiB）完全隔离。
pub const STAFF_ATTACHMENTS_QUOTA_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StaffSessionMeta {
    pub session_id: String,
    pub desktop_workspace_id: String,
    #[serde(default)]
    pub acp_session_id: Option<String>,
    #[serde(default)]
    pub memory_summary: String,
    #[serde(default)]
    pub summary_watermark_seq: u64,
    #[serde(default)]
    pub prompt_cursor_seq: u64,
    #[serde(default)]
    pub last_message_seq: u64,
    #[serde(default)]
    pub segment_index: u32,
    #[serde(default)]
    pub round: u64,
    /// 仅存活跃态，终态流转到消息分段与决策账本，避免 `state_json` 线性膨胀。
    #[serde(default)]
    pub active_proposals: Vec<StaffProposal>,
    #[serde(default)]
    pub active_workers: Vec<Worker>,
    #[serde(default)]
    pub active_questions: Vec<StaffQuestion>,
    #[serde(default)]
    pub policy_overrides: Vec<PolicyRule>,
    #[serde(default)]
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug)]
pub struct WorkspaceSessionStore {
    root: PathBuf,
}

impl WorkspaceSessionStore {
    pub fn new(state_dir: PathBuf) -> Self {
        Self { root: state_dir }
    }

    pub fn workspace_dir(&self, desktop_workspace_id: &str) -> PathBuf {
        let hash = crate::migration::workspace_hash(desktop_workspace_id);
        let short = &hash[..hash.len().min(16)];
        self.root.join("workspaces").join(short)
    }

    /// 独立空沙盒目录，作为幕僚 ACP 进程的 `cwd`（严禁在其中存放 `session.json` 或 token）。
    pub fn sandbox_dir(&self, desktop_workspace_id: &str) -> io::Result<PathBuf> {
        let dir = self.workspace_dir(desktop_workspace_id).join("sandbox");
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    pub fn attachments_dir(&self, desktop_workspace_id: &str) -> io::Result<PathBuf> {
        let dir = self.workspace_dir(desktop_workspace_id).join("attachments");
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    pub(crate) fn session_path(&self, desktop_workspace_id: &str) -> PathBuf {
        self.workspace_dir(desktop_workspace_id)
            .join("session.json")
    }

    pub(crate) fn wishes_path(&self, desktop_workspace_id: &str) -> PathBuf {
        self.workspace_dir(desktop_workspace_id).join("wishes.json")
    }

    fn maps_dir(&self, desktop_workspace_id: &str) -> PathBuf {
        self.workspace_dir(desktop_workspace_id).join("maps")
    }

    pub(crate) fn map_path(&self, desktop_workspace_id: &str, map_id: &str) -> io::Result<PathBuf> {
        if !is_safe_map_id(map_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid map_id",
            ));
        }
        Ok(self
            .maps_dir(desktop_workspace_id)
            .join(format!("{map_id}.json")))
    }

    pub(crate) fn lock_workspace(&self, desktop_workspace_id: &str) -> Arc<Mutex<u64>> {
        workspace_lock(&self.workspace_dir(desktop_workspace_id))
    }

    pub(crate) fn read_session_unlocked(
        &self,
        desktop_workspace_id: &str,
    ) -> io::Result<Option<StaffSessionMeta>> {
        match fs::read(self.session_path(desktop_workspace_id)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn decisions_path(&self, desktop_workspace_id: &str) -> PathBuf {
        self.workspace_dir(desktop_workspace_id)
            .join("staff_decisions.jsonl")
    }

    /// 加载或初始化当前桌面工作空间的唯一常驻 `StaffSessionMeta`（UUID 杜绝多工作空间撞槽）。
    pub fn load_or_init_session(&self, desktop_workspace_id: &str) -> io::Result<StaffSessionMeta> {
        let path = self.session_path(desktop_workspace_id);
        let _ = self.sandbox_dir(desktop_workspace_id)?;
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let meta = StaffSessionMeta {
                    session_id: uuid::Uuid::new_v4().simple().to_string(),
                    desktop_workspace_id: desktop_workspace_id.to_owned(),
                    acp_session_id: None,
                    memory_summary: String::new(),
                    summary_watermark_seq: 0,
                    prompt_cursor_seq: 0,
                    last_message_seq: 0,
                    segment_index: 0,
                    round: 0,
                    active_proposals: Vec::new(),
                    active_workers: Vec::new(),
                    active_questions: Vec::new(),
                    policy_overrides: Vec::new(),
                    updated_at_ms: now_ms(),
                };
                self.save_session(&meta)?;
                Ok(meta)
            }
            Err(error) => Err(error),
        }
    }

    pub fn save_session(&self, meta: &StaffSessionMeta) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(meta)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        crate::persistence::atomic_write(&self.session_path(&meta.desktop_workspace_id), &bytes)
    }

    /// 追加一条消息到分段日志并推进 `last_message_seq`（同工作空间串行化，防止并发撞号）。
    pub fn append_message(
        &self,
        desktop_workspace_id: &str,
        message: TaskMessage,
        intent: Option<MessageIntent>,
        area_id: Option<String>,
    ) -> io::Result<segments::SessionMessageRecord> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut meta = self.load_or_init_session(desktop_workspace_id)?;
        meta.last_message_seq += 1;
        let record = segments::SessionMessageRecord {
            seq: meta.last_message_seq,
            at_ms: now_ms(),
            message,
            intent,
            area_id,
        };
        let dir = self.workspace_dir(desktop_workspace_id);
        segments::append_message(&dir, &mut meta.segment_index, &record)?;
        meta.updated_at_ms = record.at_ms;
        self.save_session(&meta)?;
        Ok(record)
    }

    /// D27：手动软重置仅重置 ACP 会话与对话游标窗口，保留 `memory_summary`、愿望、地图与在跑 Worker。
    pub fn soft_reset_session(&self, desktop_workspace_id: &str) -> io::Result<StaffSessionMeta> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut meta = self.load_or_init_session(desktop_workspace_id)?;
        meta.acp_session_id = None;
        meta.round = 0;
        meta.prompt_cursor_seq = meta.last_message_seq;
        meta.updated_at_ms = now_ms();
        self.save_session(&meta)?;
        Ok(meta)
    }

    /// `/clear` 清空当前工作空间对话、分段消息与上下文摘要，并轮换 `session_id`；
    /// 保留活跃提案、在跑 Worker、待回答问题、愿望、地图与决策账本。
    pub fn clear_conversation(&self, desktop_workspace_id: &str) -> io::Result<StaffSessionMeta> {
        self.clear_conversation_with_session_id(
            desktop_workspace_id,
            uuid::Uuid::new_v4().simple().to_string(),
        )
    }

    pub fn clear_conversation_with_session_id(
        &self,
        desktop_workspace_id: &str,
        new_session_id: String,
    ) -> io::Result<StaffSessionMeta> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut meta = self.load_or_init_session(desktop_workspace_id)?;
        let dir = self.workspace_dir(desktop_workspace_id);
        segments::clear_all_segments(&dir)?;
        meta.session_id = new_session_id;
        meta.acp_session_id = None;
        meta.memory_summary.clear();
        meta.summary_watermark_seq = 0;
        meta.prompt_cursor_seq = 0;
        meta.last_message_seq = 0;
        meta.segment_index = 0;
        meta.round = 0;
        meta.updated_at_ms = now_ms();
        self.save_session(&meta)?;
        Ok(meta)
    }

    /// 仅当当前磁盘 `session_id` 仍匹配预期代际时才追加消息，防止 `/clear` 后的迟到回包污染新对话。
    pub fn append_message_if_session(
        &self,
        desktop_workspace_id: &str,
        expected_session_id: &str,
        message: TaskMessage,
        intent: Option<MessageIntent>,
        area_id: Option<String>,
    ) -> io::Result<Option<segments::SessionMessageRecord>> {
        self.append_request_if_session(
            desktop_workspace_id,
            expected_session_id,
            message,
            intent,
            area_id,
            None,
        )
    }

    pub fn append_request_if_session(
        &self,
        desktop_workspace_id: &str,
        expected_session_id: &str,
        message: TaskMessage,
        intent: Option<MessageIntent>,
        area_id: Option<String>,
        request_id: Option<&str>,
    ) -> io::Result<Option<segments::SessionMessageRecord>> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut meta = self.load_or_init_session(desktop_workspace_id)?;
        if meta.session_id != expected_session_id {
            return Ok(None);
        }
        meta.last_message_seq += 1;
        let record = segments::SessionMessageRecord {
            seq: meta.last_message_seq,
            at_ms: now_ms(),
            message,
            intent,
            area_id,
        };
        let dir = self.workspace_dir(desktop_workspace_id);
        segments::append_request(&dir, &mut meta.segment_index, &record, request_id)?;
        meta.updated_at_ms = record.at_ms;
        self.save_session(&meta)?;
        Ok(Some(record))
    }

    /// 仅当当前磁盘 `session_id` 仍匹配预期代际时才回写增量摘要，防止旧摘要器把旧记忆写回清空后的会话。
    pub fn save_summary_if_session(
        &self,
        desktop_workspace_id: &str,
        expected_session_id: &str,
        summary: String,
        watermark_seq: u64,
    ) -> io::Result<Option<StaffSessionMeta>> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut meta = self.load_or_init_session(desktop_workspace_id)?;
        if meta.session_id != expected_session_id {
            return Ok(None);
        }
        meta.memory_summary = summary;
        meta.summary_watermark_seq = watermark_seq;
        meta.updated_at_ms = now_ms();
        self.save_session(&meta)?;
        Ok(Some(meta))
    }

    pub fn append_decision(&self, record: &DecisionRecord) -> io::Result<()> {
        decisions::append_decision(&self.decisions_path(&record.desktop_workspace_id), record)
    }

    pub fn resolve_decision_target(
        &self,
        desktop_workspace_id: &str,
        target_ref: &str,
        state: DecisionState,
    ) -> io::Result<()> {
        decisions::resolve_decision_target(
            &self.decisions_path(desktop_workspace_id),
            target_ref,
            state,
            now_ms(),
        )
    }

    pub fn read_decisions(&self, desktop_workspace_id: &str) -> io::Result<Vec<DecisionRecord>> {
        decisions::read_decisions(&self.decisions_path(desktop_workspace_id))
    }

    /// 清理超出独立配额（512 MiB）的最旧幕僚图片附件，绝不触碰 `.mobile-images`。
    pub fn prune_attachments(
        &self,
        desktop_workspace_id: &str,
        quota_bytes: u64,
    ) -> io::Result<usize> {
        let dir = self.attachments_dir(desktop_workspace_id)?;
        let mut files = Vec::new();
        let mut total = 0u64;
        for entry in fs::read_dir(&dir)?.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            total = total.saturating_add(meta.len());
            files.push((modified, meta.len(), entry.path()));
        }
        if total <= quota_bytes {
            return Ok(0);
        }
        files.sort_by_key(|(modified, _, _)| *modified);
        let mut removed = 0usize;
        for (_, size, path) in files {
            if total <= quota_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(size);
                removed += 1;
            }
        }
        Ok(removed)
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
