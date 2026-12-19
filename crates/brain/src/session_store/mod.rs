//! 桌面工作空间级常驻幕僚单会话存储（零 GPUI、零 SQLite）：
//! `~/.norma/brain/workspaces/<ws-hash>/{sandbox/,session.json,messages-NNNN.jsonl,wishes.json,maps/*.json,staff_decisions.jsonl,attachments/}`

pub mod decisions;
pub mod legacy_archive;
pub mod maps;
pub mod segments;

use crate::knowledge_map::{MapError, WorkspaceAreaCatalog};
use norma::protocol::{
    DecisionRecord, DecisionState, MessageIntent, PolicyRule, StaffProposal, StaffQuestion,
    TaskMessage, Wish, WishCreator, WishOwner, WishStatus, Worker,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

fn workspace_lock(dir: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let table = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = table.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(dir.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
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

    fn session_path(&self, desktop_workspace_id: &str) -> PathBuf {
        self.workspace_dir(desktop_workspace_id)
            .join("session.json")
    }

    fn wishes_path(&self, desktop_workspace_id: &str) -> PathBuf {
        self.workspace_dir(desktop_workspace_id).join("wishes.json")
    }

    fn maps_dir(&self, desktop_workspace_id: &str) -> PathBuf {
        self.workspace_dir(desktop_workspace_id).join("maps")
    }

    fn map_path(&self, desktop_workspace_id: &str, map_id: &str) -> io::Result<PathBuf> {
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

    pub(crate) fn lock_workspace(&self, desktop_workspace_id: &str) -> Arc<Mutex<()>> {
        workspace_lock(&self.workspace_dir(desktop_workspace_id))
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

    pub fn list_wishes(&self, desktop_workspace_id: &str) -> io::Result<Vec<Wish>> {
        let path = self.wishes_path(desktop_workspace_id);
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    pub fn save_wishes(&self, desktop_workspace_id: &str, wishes: &[Wish]) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(wishes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        crate::persistence::atomic_write(&self.wishes_path(desktop_workspace_id), &bytes)
    }

    /// 幕僚创建愿望（D10/D27：允许在用户要求时建未勾选 `Me` 愿望，始终以 `WishStatus::Open` 创建）。
    pub fn staff_create_wish(
        &self,
        desktop_workspace_id: &str,
        owner: WishOwner,
        title: String,
        area_id: Option<String>,
        project_name: Option<String>,
        note: Option<String>,
    ) -> io::Result<Wish> {
        let mut wishes = self.list_wishes(desktop_workspace_id)?;
        let now = now_ms();
        let wish = Wish {
            id: format!("w-{}", uuid::Uuid::new_v4().simple()),
            title,
            note,
            owner,
            created_by: WishCreator::Staff,
            area_id,
            project_name_snapshot: project_name,
            status: WishStatus::Open,
            map_id: None,
            created_at_ms: now,
            updated_at_ms: now,
        };
        wishes.insert(0, wish.clone());
        self.save_wishes(desktop_workspace_id, &wishes)?;
        Ok(wish)
    }

    /// 幕僚更新愿望：Rust 硬拦截任何对 `Me` 愿望的修改。
    pub fn staff_update_wish(
        &self,
        desktop_workspace_id: &str,
        wish_id: &str,
        title: Option<String>,
        note: Option<String>,
        area_id: Option<Option<String>>,
        catalog: &WorkspaceAreaCatalog,
    ) -> Result<Wish, MapError> {
        let mut wishes = self
            .list_wishes(desktop_workspace_id)
            .map_err(|e| MapError::new("wish.io_error", e.to_string(), "Retry later"))?;
        let wish = wishes.iter_mut().find(|w| w.id == wish_id).ok_or_else(|| {
            MapError::new("wish.not_found", wish_id, "Call `norma brain wish list`")
        })?;
        if wish.owner == WishOwner::Me {
            return Err(MapError::new(
                "staff.denied.wish_me_mutation",
                format!("AI cannot modify personal Me wish `{wish_id}`"),
                "Only the user can edit or complete personal Me wishes",
            ));
        }
        if let Some(title) = title {
            wish.title = title;
        }
        if let Some(note) = note {
            wish.note = Some(note);
        }
        if let Some(next_area) = area_id {
            if let Some(id) = next_area.as_deref() {
                let Some(name) = catalog.name_of(id) else {
                    return Err(MapError::new(
                        "map.invalid_area_id",
                        format!("area `{id}` does not belong to this workspace"),
                        format!("Use one of: {:?}", catalog.valid_ids()),
                    ));
                };
                wish.project_name_snapshot = Some(name.to_owned());
            } else {
                wish.project_name_snapshot = None;
            }
            wish.area_id = next_area;
        }
        wish.updated_at_ms = now_ms();
        let updated = wish.clone();
        self.save_wishes(desktop_workspace_id, &wishes)
            .map_err(|e| MapError::new("wish.io_error", e.to_string(), "Retry later"))?;
        Ok(updated)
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
