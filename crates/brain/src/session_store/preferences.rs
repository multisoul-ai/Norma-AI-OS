//! 工作空间级幕僚模型与强度偏好存储：独立落盘在 `workspaces/<ws-hash>/staff_preferences.json`，
//! 避免与 `session.json` 的高频消息/摘要/Worker 写入竞争，且不受上下文软重置影响。

use super::{now_ms, WorkspaceSessionStore};
use crate::backend::BackendKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct WorkspaceModelOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl WorkspaceModelOverride {
    pub fn is_default(&self) -> bool {
        self.model.is_none() && self.effort.is_none()
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct WorkspaceStaffPreferences {
    #[serde(default)]
    pub by_backend: BTreeMap<String, WorkspaceModelOverride>,
    #[serde(default)]
    pub updated_at_ms: i64,
}

impl WorkspaceStaffPreferences {
    pub fn backend_key(kind: BackendKind) -> &'static str {
        match kind {
            BackendKind::ClaudeCode => "claude",
            BackendKind::Codex => "codex",
            BackendKind::OpenCode => "opencode",
            BackendKind::Antigravity => "antigravity",
        }
    }

    pub fn for_backend(&self, kind: BackendKind) -> WorkspaceModelOverride {
        self.by_backend
            .get(Self::backend_key(kind))
            .cloned()
            .unwrap_or_default()
    }

    pub fn set_for_backend(
        &mut self,
        kind: BackendKind,
        selection: WorkspaceModelOverride,
        at_ms: i64,
    ) {
        let key = Self::backend_key(kind);
        if selection.is_default() {
            self.by_backend.remove(key);
        } else {
            self.by_backend.insert(key.to_owned(), selection);
        }
        self.updated_at_ms = at_ms;
    }
}

impl WorkspaceSessionStore {
    pub fn preferences_path(&self, desktop_workspace_id: &str) -> PathBuf {
        self.workspace_dir(desktop_workspace_id)
            .join("staff_preferences.json")
    }

    /// 读取当前工作空间的幕僚偏好；文件不存在返回默认，损坏或 IO 错误原样上抛以显式提示。
    pub fn load_preferences(
        &self,
        desktop_workspace_id: &str,
    ) -> io::Result<WorkspaceStaffPreferences> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.preferences_path(desktop_workspace_id);
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(WorkspaceStaffPreferences::default())
            }
            Err(error) => Err(error),
        }
    }

    /// 原子保存当前工作空间的幕僚偏好，仅影响本工作空间，不触碰 `session.json` 与其他工作空间。
    pub fn save_preferences(
        &self,
        desktop_workspace_id: &str,
        preferences: &WorkspaceStaffPreferences,
    ) -> io::Result<()> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut to_save = preferences.clone();
        if to_save.updated_at_ms == 0 {
            to_save.updated_at_ms = now_ms();
        }
        let bytes = serde_json::to_vec_pretty(&to_save)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        crate::persistence::atomic_write(&self.preferences_path(desktop_workspace_id), &bytes)
    }

    /// 在工作空间锁内仅更新指定后端偏好并原子落盘，避免初始读盘完成前覆写抹掉其他后端配置。
    pub fn update_backend_preference(
        &self,
        desktop_workspace_id: &str,
        kind: BackendKind,
        selection: WorkspaceModelOverride,
        at_ms: i64,
    ) -> io::Result<()> {
        let lock = self.lock_workspace(desktop_workspace_id);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.preferences_path(desktop_workspace_id);
        let mut prefs = match fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice::<WorkspaceStaffPreferences>(&bytes).unwrap_or_default()
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                WorkspaceStaffPreferences::default()
            }
            Err(error) => return Err(error),
        };
        prefs.set_for_backend(kind, selection, if at_ms == 0 { now_ms() } else { at_ms });
        let bytes = serde_json::to_vec_pretty(&prefs)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        crate::persistence::atomic_write(&path, &bytes)
    }
}
