//! 分段追加消息日志（`messages-NNNN.jsonl`）：
//! 避免把全量消息塞进单个 `session.json` 导致每轮十多次全量 `fsync`；
//! 支持倒序按页懒加载、跨页按 `seq` 锚点定位与崩溃尾行半截容错。

use norma::protocol::{MessageIntent, TaskMessage};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const MAX_SEGMENT_MESSAGES: usize = 500;
pub const MAX_SEGMENT_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SessionMessageRecord {
    pub seq: u64,
    pub at_ms: i64,
    pub message: TaskMessage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<MessageIntent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_id: Option<String>,
}

pub fn segment_path(dir: &Path, index: u32) -> PathBuf {
    dir.join(format!("messages-{index:04}.jsonl"))
}

/// 追加写入一条消息记录；若当前分段超条数或字节阈值，先滚转到下一段。
pub fn append_message(
    dir: &Path,
    segment_index: &mut u32,
    record: &SessionMessageRecord,
) -> io::Result<()> {
    append_request(dir, segment_index, record, None)
}

pub(super) fn append_request(
    dir: &Path,
    segment_index: &mut u32,
    record: &SessionMessageRecord,
    request_id: Option<&str>,
) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut path = segment_path(dir, *segment_index);
    if should_rotate(&path)? {
        *segment_index = segment_index
            .checked_add(1)
            .ok_or_else(|| io::Error::other("message segment index overflow"))?;
        path = segment_path(dir, *segment_index);
    }
    #[derive(Serialize)]
    struct Entry<'a> {
        #[serde(flatten)]
        record: &'a SessionMessageRecord,
        #[serde(skip_serializing_if = "Option::is_none")]
        request_id: Option<&'a str>,
    }
    let mut line = serde_json::to_vec(&Entry { record, request_id })
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    line.push(b'\n');
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    file.write_all(&line)?;
    file.sync_data()?;
    Ok(())
}

fn should_rotate(path: &Path) -> io::Result<bool> {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if meta.len() >= MAX_SEGMENT_BYTES {
        return Ok(true);
    }
    let content = fs::read_to_string(path)?;
    Ok(content.lines().count() >= MAX_SEGMENT_MESSAGES)
}

/// 列出目录中全部消息分段号（升序）。
pub fn list_segment_indices(dir: &Path) -> io::Result<Vec<u32>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut indices = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Some(rest) = name
            .strip_prefix("messages-")
            .and_then(|s| s.strip_suffix(".jsonl"))
        {
            if let Ok(idx) = rest.parse::<u32>() {
                indices.push(idx);
            }
        }
    }
    indices.sort_unstable();
    Ok(indices)
}

/// 读取单个分段；末尾遇到崩溃遗留的半截 JSON 行时记录告警并忽略，不阻塞会话恢复。
pub fn read_segment(path: &Path) -> io::Result<Vec<SessionMessageRecord>> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let lines: Vec<&str> = content.lines().collect();
    let total = lines.len();
    let mut out = Vec::with_capacity(total);
    for (idx, line) in lines.into_iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<SessionMessageRecord>(trimmed) {
            Ok(record) => out.push(record),
            Err(error) if idx + 1 == total => {
                tracing::warn!(
                    path = %path.display(),
                    %error,
                    "忽略消息分段末尾不完整的 JSON 行"
                );
            }
            Err(error) => {
                tracing::warn!(
                    path = %path.display(),
                    line = idx + 1,
                    %error,
                    "跳过损坏的消息记录行"
                );
            }
        }
    }
    Ok(out)
}

/// 倒序按页读取：`before_seq` 为空取最新 `limit` 条，返回值按 `seq` 升序排列。
pub fn read_page(
    dir: &Path,
    before_seq: Option<u64>,
    limit: usize,
) -> io::Result<Vec<SessionMessageRecord>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let indices = list_segment_indices(dir)?;
    let mut collected = Vec::new();
    for index in indices.into_iter().rev() {
        let records = read_segment(&segment_path(dir, index))?;
        for record in records.into_iter().rev() {
            if before_seq.is_some_and(|bound| record.seq >= bound) {
                continue;
            }
            collected.push(record);
            if collected.len() >= limit {
                collected.reverse();
                return Ok(collected);
            }
        }
    }
    collected.reverse();
    Ok(collected)
}

/// 读取最近 N 条纯对话消息（仅 `User` 与已完成的 `Staff`，排除 `WorkerStarted` 等系统噪声）。
pub fn read_recent_dialogue(dir: &Path, limit: usize) -> io::Result<Vec<SessionMessageRecord>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let indices = list_segment_indices(dir)?;
    let mut collected = Vec::new();
    for index in indices.into_iter().rev() {
        let records = read_segment(&segment_path(dir, index))?;
        for record in records.into_iter().rev() {
            let is_dialogue = matches!(
                &record.message,
                TaskMessage::User { .. } | TaskMessage::Staff(_) | TaskMessage::Answered { .. }
            );
            if !is_dialogue {
                continue;
            }
            collected.push(record);
            if collected.len() >= limit {
                collected.reverse();
                return Ok(collected);
            }
        }
    }
    collected.reverse();
    Ok(collected)
}

/// 读取 `seq > after_seq` 的全部新增消息（用于单调游标增量注入与后台增量摘要）。
pub fn read_after_seq(dir: &Path, after_seq: u64) -> io::Result<Vec<SessionMessageRecord>> {
    let indices = list_segment_indices(dir)?;
    let mut out = Vec::new();
    for index in indices {
        let records = read_segment(&segment_path(dir, index))?;
        if records.last().is_some_and(|last| last.seq <= after_seq) {
            continue;
        }
        for record in records {
            if record.seq > after_seq {
                out.push(record);
            }
        }
    }
    Ok(out)
}

/// 跨页锚点定位：返回包含 `target_seq` 的上下 `radius` 条消息窗口。
pub fn read_around_seq(
    dir: &Path,
    target_seq: u64,
    radius: usize,
) -> io::Result<Vec<SessionMessageRecord>> {
    let indices = list_segment_indices(dir)?;
    let mut all = Vec::new();
    for index in indices {
        all.extend(read_segment(&segment_path(dir, index))?);
    }
    let Some(pos) = all.iter().position(|r| r.seq == target_seq) else {
        return Ok(Vec::new());
    };
    let start = pos.saturating_sub(radius);
    let end = (pos + radius + 1).min(all.len());
    Ok(all[start..end].to_vec())
}

/// 删除工作空间目录下全部消息分段文件（`messages-*.jsonl`），供 `/clear` 清空当前对话使用。
pub fn clear_all_segments(dir: &Path) -> io::Result<usize> {
    let mut removed = 0usize;
    for index in list_segment_indices(dir)? {
        let path = segment_path(dir, index);
        match fs::remove_file(&path) {
            Ok(()) => removed += 1,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(removed)
}
