//! 幕僚任务操作协议（`StaffOp`）。从 `staff.rs` 拆出以保持单文件 ≤ 500 行。

use super::{MapNodeRef, TaskPhase};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum StaffOp {
    Create {
        title: String,
    },
    List,
    Message {
        task_id: String,
        text: String,
    },
    Reply {
        task_id: String,
        text: String,
    },
    Phase {
        task_id: String,
        phase: TaskPhase,
    },
    Propose {
        task_id: String,
        agent: String,
        title: String,
        prompt: String,
        why: String,
        /// 幕僚指定的模型；None 沿用该 CLI 的默认模型。
        #[serde(default)]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        map_ref: Option<MapNodeRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replaces: Option<u64>,
    },
    Adopt {
        task_id: String,
        proposal_id: u64,
    },
    /// 幕僚自己派活：是否直接派发由宿主按策略决定，不满足条件时降级为提议。
    Assign {
        task_id: String,
        agent: String,
        title: String,
        prompt: String,
        why: String,
        /// 已送达的同任务提议标题，用来核对原负责人。
        #[serde(default)]
        owner_of: Option<String>,
        /// 通过原提议 ID 精确核对跨项目原负责人。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner_of_proposal: Option<u64>,
        /// 续派给该 dispatch_id 的已有 Worker（同一张卡片），不新建。
        #[serde(default)]
        worker: Option<String>,
        #[serde(default)]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        map_ref: Option<MapNodeRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replaces: Option<u64>,
    },
    /// 用户移除 / 撤销移除一个 Worker（按 dispatch_id）；幕僚命令里没有这两个。
    RemoveWorker {
        task_id: String,
        worker: String,
    },
    RestoreWorker {
        task_id: String,
        worker: String,
    },
    /// 归档或取消归档。常驻单会话对幕僚禁用。
    Archive {
        task_id: String,
        archived: bool,
    },
}

impl StaffOp {
    pub fn task_id(&self) -> Option<&str> {
        match self {
            Self::Create { .. } | Self::List => None,
            Self::Message { task_id, .. }
            | Self::Reply { task_id, .. }
            | Self::Phase { task_id, .. }
            | Self::Propose { task_id, .. }
            | Self::Adopt { task_id, .. }
            | Self::Assign { task_id, .. }
            | Self::RemoveWorker { task_id, .. }
            | Self::RestoreWorker { task_id, .. }
            | Self::Archive { task_id, .. } => Some(task_id),
        }
    }
}
