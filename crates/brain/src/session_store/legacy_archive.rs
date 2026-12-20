//! 纯只读旧版 `tasks.json` 历史归档读取器。
//! 绝不调用 `TaskStore::load`、绝不重命名 `.bak.json`、绝不改写磁盘上的任何历史文件。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct LegacyArchiveMessage {
    pub role: String,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct LegacyArchiveTask {
    pub id: String,
    pub title: String,
    pub area_id: String,
    pub project_name: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub messages: Vec<LegacyArchiveMessage>,
}

#[derive(Clone, Debug)]
pub struct LegacyProjectRef {
    pub area_id: String,
    pub project_name: String,
    pub project_workspace_id: String,
}

/// 仅聚合当前仍在工作空间内的项目；坏文件或未知格式记录告警后跳过，绝不写入或重命名。
pub fn read_workspace_legacy_archive(
    state_dir: &Path,
    projects: &[LegacyProjectRef],
) -> Vec<LegacyArchiveTask> {
    let mut dedup: std::collections::HashMap<(String, String), LegacyArchiveTask> =
        std::collections::HashMap::new();
    for project in projects {
        let dir = state_dir
            .join("projects")
            .join(crate::migration::workspace_hash(
                &project.project_workspace_id,
            ));
        for filename in ["tasks.json", "tasks.v2.bak.json", "tasks.v1.bak.json"] {
            let path = dir.join(filename);
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            match parse_legacy_snapshot(&bytes, project) {
                Ok(tasks) => {
                    for task in tasks {
                        let key = (task.area_id.clone(), task.id.clone());
                        let replace = dedup
                            .get(&key)
                            .is_none_or(|old| task.updated_at > old.updated_at);
                        if replace {
                            dedup.insert(key, task);
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        path = %path.display(),
                        %error,
                        "跳过无法解析的只读历史归档文件"
                    );
                }
            }
        }
    }
    let mut out: Vec<LegacyArchiveTask> = dedup.into_values().collect();
    out.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

fn parse_legacy_snapshot(
    bytes: &[u8],
    project: &LegacyProjectRef,
) -> Result<Vec<LegacyArchiveTask>, serde_json::Error> {
    let root: Value = serde_json::from_slice(bytes)?;
    let Some(tasks) = root.get("tasks").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for task in tasks {
        let Some(id) = task.get("id").and_then(Value::as_str) else {
            continue;
        };
        if id.trim().is_empty() {
            continue;
        }
        let title = task
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("历史会话")
            .to_owned();
        let created_at = task.get("created_at").and_then(Value::as_u64).unwrap_or(0);
        let updated_at = task
            .get("updated_at")
            .and_then(Value::as_u64)
            .unwrap_or(created_at);
        let messages = extract_messages(task.get("messages").and_then(Value::as_array));
        out.push(LegacyArchiveTask {
            id: id.to_owned(),
            title,
            area_id: project.area_id.clone(),
            project_name: project.project_name.clone(),
            created_at,
            updated_at,
            messages,
        });
    }
    Ok(out)
}

fn extract_messages(raw: Option<&Vec<Value>>) -> Vec<LegacyArchiveMessage> {
    let Some(items) = raw else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        if let Some(user) = item.get("User") {
            if let Some(text) = user.get("text").and_then(Value::as_str) {
                out.push(LegacyArchiveMessage {
                    role: "user".into(),
                    text: text.to_owned(),
                });
            }
        } else if let Some(staff) = item.get("Staff") {
            let text = staff
                .get("parts")
                .and_then(Value::as_array)
                .map(|parts| {
                    parts
                        .iter()
                        .filter_map(|part| part.get("Text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .or_else(|| staff.get("text").and_then(Value::as_str).map(str::to_owned))
                .unwrap_or_default();
            if !text.trim().is_empty() {
                out.push(LegacyArchiveMessage {
                    role: "staff".into(),
                    text,
                });
            }
        } else if let Some(text) = item.get("text").and_then(Value::as_str) {
            let role = item
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("message")
                .to_owned();
            if !text.trim().is_empty() {
                out.push(LegacyArchiveMessage {
                    role,
                    text: text.to_owned(),
                });
            }
        }
    }
    out
}
