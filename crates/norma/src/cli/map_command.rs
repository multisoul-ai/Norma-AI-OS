//! `norma brain wish ...` 与 `norma brain map ...` CLI 子命令解析。
//! 兼容 `staff_shell.rs` 单引号 `--json` 入参，并为超大图提供 `--json-file`（≤256 KiB）通道。

use super::operation::non_blank_task;
use crate::protocol::{
    ChartMapPayload, ExpandFogPayload, MapPatchOp, MapWorkerAction, NodeStatus, StaffMapOp,
    StaffWishOp, WishOwner,
};
use clap::{Args, Subcommand, ValueEnum};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::path::PathBuf;

/// 同时接受裸数组 `[...]` 与对象包装 `{"ops":[...]}` / `{"operations":[...]}`，避免模型首调 `map patch` 因外层包装报错。
#[derive(Deserialize)]
#[serde(untagged)]
enum PatchOpsInput {
    Bare(Vec<MapPatchOp>),
    Wrapped {
        #[serde(alias = "operations")]
        ops: Vec<MapPatchOp>,
    },
}

const CREATE_SCHEMA_HINT: &str = r#"期望 JSON：{"destination_summary":"目标","notes":"","nodes":[{"id":"n1","title":"标题","question_or_goal":"说明","category":"research|grilling|prototype|execution|fog|destination","actor":"ai|hitl|me","area_id":"可选","blocked_by":[]}]}"#;
const PATCH_SCHEMA_HINT: &str = r#"期望 JSON 数组或 {"ops":[...]}，元素为 {"op":"upsert_node","node":{...}} | {"op":"set_edges","node_id":"...","blocked_by":[...]} | {"op":"set_destination","summary":"..."} | {"op":"set_notes","notes":"..."} | {"op":"remove_draft_node","node_id":"..."} | {"op":"update_summary","node_id":"...","summary":"..."}"#;
const EXPAND_SCHEMA_HINT: &str =
    r#"期望 JSON：{"nodes":[...],"exit_node_ids":["..."],"resolution_summary":"..."}"#;

/// 限制单次 JSON 载荷文件最大 256 KiB，防止误读大文件或撑爆内存。
pub const MAX_MAP_JSON_FILE_BYTES: u64 = 256 * 1024;

#[derive(Debug, Args)]
pub(super) struct WishArgs {
    #[command(subcommand)]
    command: WishCommand,
}

#[derive(Debug, Subcommand)]
enum WishCommand {
    List,
    Create {
        #[arg(long, value_enum, default_value_t = OwnerValue::Agent)]
        owner: OwnerValue,
        #[arg(long, value_parser = non_blank_task)]
        title: String,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    Update {
        wish_id: String,
        #[arg(long, value_parser = non_blank_task)]
        title: Option<String>,
        #[arg(long)]
        note: Option<String>,
        /// 传 `multi` 表示显式改为多项目，否则为目标项目 `area_id`。
        #[arg(long)]
        project: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum OwnerValue {
    Me,
    Agent,
}

impl WishArgs {
    pub(super) fn into_op(self) -> StaffWishOp {
        match self.command {
            WishCommand::List => StaffWishOp::List,
            WishCommand::Create {
                owner,
                title,
                project,
                note,
            } => StaffWishOp::Create {
                owner: match owner {
                    OwnerValue::Me => WishOwner::Me,
                    OwnerValue::Agent => WishOwner::Agent,
                },
                title,
                area_id: normalize_project_arg(project),
                note,
            },
            WishCommand::Update {
                wish_id,
                title,
                note,
                project,
            } => StaffWishOp::Update {
                wish_id,
                title,
                note,
                area_id: project.map(|value| {
                    if value.eq_ignore_ascii_case("multi") {
                        None
                    } else {
                        Some(value)
                    }
                }),
            },
        }
    }
}

#[derive(Debug, Args)]
pub(super) struct MapArgs {
    #[command(subcommand)]
    command: MapCommand,
}

#[derive(Debug, Args)]
struct JsonInput {
    #[arg(
        long,
        conflicts_with = "json_file",
        required_unless_present = "json_file"
    )]
    json: Option<String>,
    #[arg(
        long = "json-file",
        alias = "ops-file",
        conflicts_with = "json",
        required_unless_present = "json"
    )]
    json_file: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
enum MapCommand {
    /// 按 map_id 或 wish_id 读取完整知识地图、当前 revision 与拓扑层级。
    Get { id: String },
    /// 为愿望首建知识地图。
    Create {
        #[arg(long)]
        wish: String,
        #[command(flatten)]
        input: JsonInput,
    },
    /// 带乐观锁原子批量修图。
    Patch {
        map_id: String,
        #[arg(long)]
        rev: u64,
        #[command(flatten)]
        input: JsonInput,
    },
    /// 原子拨开战争迷雾并自动重写下游依赖。
    ExpandFog {
        map_id: String,
        #[arg(long)]
        rev: u64,
        #[arg(long)]
        fog: String,
        #[command(flatten)]
        input: JsonInput,
    },
    /// AI 推进自身可写节点的状态（MapWorker 支持 `running`，并发标记多节点进行中）。
    SetNodeStatus {
        map_id: String,
        #[arg(long)]
        rev: u64,
        #[arg(long)]
        node: String,
        #[arg(long, value_enum)]
        status: AiNodeStatusValue,
        #[arg(long)]
        summary: Option<String>,
        #[arg(long = "artifacts-json")]
        artifacts_json: Option<String>,
        #[arg(long)]
        reason: Option<String>,
    },
    /// Super 操控本推进图唯一 ACP Worker（启动、补充发信/显式打断、取消、查状态）。
    Worker {
        #[command(subcommand)]
        action: MapWorkerSubcommand,
    },
}

#[derive(Debug, Subcommand)]
enum MapWorkerSubcommand {
    /// 启动或续跑本推进图唯一 ACP Worker。
    Start {
        map_id: String,
        #[arg(long)]
        backend: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        #[arg(long)]
        node: Option<String>,
        #[arg(long)]
        prompt: Option<String>,
    },
    /// 向本推进图唯一 ACP Worker 发送补充指令（默认排队，传 `--interrupt` 显式打断当前轮）。
    Send {
        map_id: String,
        #[arg(long, value_parser = non_blank_task)]
        text: String,
        #[arg(long, default_value_t = false)]
        interrupt: bool,
        #[arg(long)]
        node: Option<String>,
    },
    /// 暂停并取消本推进图唯一 ACP Worker 当前轮次。
    Cancel { map_id: String },
    /// 查询本推进图唯一 ACP Worker 当前状态与待收信箱计数。
    Status { map_id: String },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum AiNodeStatusValue {
    Ready,
    Running,
    Done,
    Failed,
}

impl MapArgs {
    pub(super) fn into_op(self) -> Result<StaffMapOp, String> {
        match self.command {
            MapCommand::Get { id } => Ok(StaffMapOp::Get { id }),
            MapCommand::Create { wish, input } => {
                let payload: ChartMapPayload = load_json_input(&input, CREATE_SCHEMA_HINT)?;
                Ok(StaffMapOp::Create {
                    wish_id: wish,
                    payload,
                })
            }
            MapCommand::Patch { map_id, rev, input } => {
                let ops = match load_json_input::<PatchOpsInput>(&input, PATCH_SCHEMA_HINT)? {
                    PatchOpsInput::Bare(ops) | PatchOpsInput::Wrapped { ops } => ops,
                };
                Ok(StaffMapOp::Patch {
                    map_id,
                    expected_revision: rev,
                    ops,
                })
            }
            MapCommand::ExpandFog {
                map_id,
                rev,
                fog,
                input,
            } => {
                let payload: ExpandFogPayload = load_json_input(&input, EXPAND_SCHEMA_HINT)?;
                Ok(StaffMapOp::ExpandFog {
                    map_id,
                    expected_revision: rev,
                    fog_node_id: fog,
                    payload,
                })
            }
            MapCommand::SetNodeStatus {
                map_id,
                rev,
                node,
                status,
                summary,
                artifacts_json,
                reason,
            } => {
                let artifact_refs = match artifacts_json {
                    Some(raw) => serde_json::from_str::<Vec<String>>(&raw)
                        .map_err(|_| "无效的 --artifacts-json 参数（需要字符串数组）".to_owned())?,
                    None => Vec::new(),
                };
                Ok(StaffMapOp::SetNodeStatus {
                    map_id,
                    expected_revision: rev,
                    node_id: node,
                    status: match status {
                        AiNodeStatusValue::Ready => NodeStatus::Ready,
                        AiNodeStatusValue::Running => NodeStatus::Running,
                        AiNodeStatusValue::Done => NodeStatus::Done,
                        AiNodeStatusValue::Failed => NodeStatus::Failed,
                    },
                    summary,
                    artifact_refs,
                    reason,
                })
            }
            MapCommand::Worker { action } => Ok(StaffMapOp::Worker {
                action: match action {
                    MapWorkerSubcommand::Start {
                        map_id,
                        backend,
                        model,
                        effort,
                        node,
                        prompt,
                    } => MapWorkerAction::Start {
                        map_id,
                        backend,
                        model,
                        effort,
                        focus_node_id: node,
                        prompt,
                    },
                    MapWorkerSubcommand::Send {
                        map_id,
                        text,
                        interrupt,
                        node,
                    } => MapWorkerAction::Send {
                        map_id,
                        text,
                        interrupt,
                        focus_node_id: node,
                    },
                    MapWorkerSubcommand::Cancel { map_id } => MapWorkerAction::Cancel { map_id },
                    MapWorkerSubcommand::Status { map_id } => MapWorkerAction::Status { map_id },
                },
            }),
        }
    }
}

fn normalize_project_arg(project: Option<String>) -> Option<String> {
    project.and_then(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("multi") {
            None
        } else {
            Some(trimmed.to_owned())
        }
    })
}

/// 读取 `--json` 或 `--json-file`（仅允许当前目录内的 `.tmp-*.json` 且 ≤256 KiB，读完立即清理）。
fn load_json_input<T: DeserializeOwned>(input: &JsonInput, hint: &str) -> Result<T, String> {
    if let Some(raw) = &input.json {
        return serde_json::from_str(raw)
            .map_err(|error| format!("无效的地图 JSON：{error}。{hint}"));
    }
    let path = input
        .json_file
        .as_ref()
        .ok_or_else(|| "必须提供 --json 或 --json-file".to_owned())?;
    let cwd = std::env::current_dir().map_err(|error| format!("无法获取当前目录：{error}"))?;
    let cwd = std::fs::canonicalize(&cwd).map_err(|error| format!("无法解析当前目录：{error}"))?;
    let joined = if path.is_absolute() {
        path.clone()
    } else {
        cwd.join(path)
    };
    let canonical =
        std::fs::canonicalize(&joined).map_err(|error| format!("找不到 JSON 载荷文件：{error}"))?;
    if !canonical.starts_with(&cwd) {
        return Err("安全拦截：--json-file 必须位于当前沙盒目录内".to_owned());
    }
    let file_name = canonical
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if !file_name.starts_with(".tmp-") || !file_name.ends_with(".json") {
        return Err("安全拦截：--json-file 仅接受沙盒内的 .tmp-*.json 临时载荷文件".to_owned());
    }
    let meta =
        std::fs::metadata(&canonical).map_err(|error| format!("无法读取载荷文件信息：{error}"))?;
    if meta.len() > MAX_MAP_JSON_FILE_BYTES {
        return Err(format!(
            "载荷文件超过上限（最大 {} 字节）",
            MAX_MAP_JSON_FILE_BYTES
        ));
    }
    let content = std::fs::read_to_string(&canonical)
        .map_err(|error| format!("读取载荷文件失败：{error}"))?;
    let _ = std::fs::remove_file(&canonical);
    serde_json::from_str(&content).map_err(|error| format!("无效的地图 JSON：{error}。{hint}"))
}
