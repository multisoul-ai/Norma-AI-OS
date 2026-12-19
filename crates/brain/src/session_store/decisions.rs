//! 工作空间永久决策账本（`staff_decisions.jsonl`）：
//! 独立于 SQLite 7 天调试轨迹，支持永久留存、尾行崩溃容错与待处理状态折叠去重。

use norma::protocol::{DecisionRecord, DecisionState};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "entry", rename_all = "snake_case")]
enum DecisionLogEntry {
    Record(Box<DecisionRecord>),
    ResolveTarget {
        target_ref: String,
        state: DecisionState,
        resolved_at_ms: i64,
    },
}

pub fn append_decision(path: &Path, record: &DecisionRecord) -> io::Result<()> {
    append_entry(path, &DecisionLogEntry::Record(Box::new(record.clone())))
}

/// 将指定 `target_ref`（如提案 ID 或问题 ID）的原 `Pending` 记录折叠为 `Resolved`，
/// 使其自动移出「待处理」标签并在「全部」保留更新后的状态徽标。
pub fn resolve_decision_target(
    path: &Path,
    target_ref: &str,
    state: DecisionState,
    resolved_at_ms: i64,
) -> io::Result<()> {
    append_entry(
        path,
        &DecisionLogEntry::ResolveTarget {
            target_ref: target_ref.to_owned(),
            state,
            resolved_at_ms,
        },
    )
}

fn append_entry(path: &Path, entry: &DecisionLogEntry) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut line = serde_json::to_vec(entry)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    line.push(b'\n');
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(&line)?;
    file.sync_data()?;
    Ok(())
}

/// 读取并折叠状态更新，按时间倒序返回（最新在前）；容忍末尾不完整 JSON 行。
pub fn read_decisions(path: &Path) -> io::Result<Vec<DecisionRecord>> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let lines: Vec<&str> = content.lines().collect();
    let total = lines.len();
    let mut records: Vec<DecisionRecord> = Vec::new();
    let mut resolved_targets: BTreeMap<String, DecisionState> = BTreeMap::new();

    for (idx, line) in lines.into_iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<DecisionLogEntry>(trimmed) {
            Ok(DecisionLogEntry::Record(record)) => records.push(*record),
            Ok(DecisionLogEntry::ResolveTarget {
                target_ref, state, ..
            }) => {
                resolved_targets.insert(target_ref, state);
            }
            Err(_) => match serde_json::from_str::<DecisionRecord>(trimmed) {
                Ok(record) => records.push(record),
                Err(error) if idx + 1 == total => {
                    tracing::warn!(
                        path = %path.display(),
                        %error,
                        "忽略 staff_decisions.jsonl 末尾半截 JSON 行"
                    );
                }
                Err(error) => {
                    tracing::warn!(
                        path = %path.display(),
                        line = idx + 1,
                        %error,
                        "跳过损坏的决策记录行"
                    );
                }
            },
        }
    }

    for record in &mut records {
        if record.state == DecisionState::Pending {
            if let Some(target_ref) = record.target_ref.as_deref() {
                if let Some(&next_state) = resolved_targets.get(target_ref) {
                    record.state = next_state;
                }
            }
        }
    }
    records.reverse();
    Ok(records)
}
