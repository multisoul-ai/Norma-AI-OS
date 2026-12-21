//! 推进图唯一 ACP Worker 的协议类型：静态引擎配置、独立运行态、轻量轨迹与 Super 操控指令。

use serde::{Deserialize, Serialize};

/// 推进图选定的唯一 ACP Worker 配置（随 `KnowledgeMap` 静态落盘，不因高频运行态变动而改 revision）。
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct MapWorkerConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<MapWorkerGrant>,
    /// 一期支持 `claude`、`codex`、`antigravity`。
    pub backend: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// 由宿主在用户确认目标时冻结，不从可变节点、Worker 报告或幕僚补充指令派生。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MapWorkerGrant {
    pub confirmed_goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    pub project_roots: Vec<std::path::PathBuf>,
    pub confirmed_at_ms: i64,
}

/// 推进图唯一 ACP Worker 的生命周期状态。
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MapWorkerStatus {
    #[default]
    Idle,
    Running,
    WaitingPermission,
    WaitingQuestion,
    PausedHitl,
    Failed,
    Completed,
}

impl MapWorkerStatus {
    /// 是否正在执行或挂起等待用户实时回传（决定愿望删除保护与活跃指标）。
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Running | Self::WaitingPermission | Self::WaitingQuestion
        )
    }
}

/// 推进图唯一 ACP Worker 的高频运行态，独立持久化到 `maps/<map_id>.worker.json`，绝不触发 `KnowledgeMap.revision`。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MapWorkerRun {
    pub run_id: String,
    pub map_id: String,
    #[serde(default)]
    pub status: MapWorkerStatus,
    pub backend: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_focus_node_id: Option<String>,
    pub started_at_ms: i64,
    pub last_activity_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_reason: Option<String>,
    #[serde(default)]
    pub no_progress_continues: u32,
    #[serde(default)]
    pub queued_messages: usize,
}

/// 独立轨迹文件 `maps/<map_id>.trace.jsonl` 的单条记录类型。
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MapWorkerTraceKind {
    Thinking,
    Tool,
    Permission,
    Question,
    Message,
    System,
    TurnEnd,
}

/// 持久化到 `maps/<map_id>.trace.jsonl` 的轻量 ACP 执行轨迹条目。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MapWorkerTraceEntry {
    pub seq: u64,
    pub at_ms: i64,
    pub kind: MapWorkerTraceKind,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// Super（幕僚主 Agent）操控某张推进图唯一 ACP Worker（Subagent）的标准指令。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MapWorkerAction {
    Start {
        map_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        backend: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        focus_node_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
    },
    Send {
        map_id: String,
        text: String,
        #[serde(default)]
        interrupt: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        focus_node_id: Option<String>,
    },
    Cancel {
        map_id: String,
    },
    Status {
        map_id: String,
    },
}

impl MapWorkerAction {
    pub fn map_id(&self) -> &str {
        match self {
            Self::Start { map_id, .. }
            | Self::Send { map_id, .. }
            | Self::Cancel { map_id }
            | Self::Status { map_id } => map_id,
        }
    }
}
