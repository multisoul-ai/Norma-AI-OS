//! 后台大脑通过 `norma brain …` 使用的命令。
//!
//! 这些命令不属于 Agent 编排：调用方不是 Agent 卡片，而是 App 为大脑生成的进程，
//! 用 App 启动时下发的一次性 token 鉴权。

use serde::{Deserialize, Serialize};

/// Stable project identity plus the current live host route; neither alone is sufficient.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct BrainScope {
    pub workspace_id: String,
    pub route_id: String,
}

/// 汇报的用途：`Reply` 是对用户请求的文字回复，必须在岛内对话里显示；
/// `Status` 是幕僚主动播报的进展，是否朗读由播报设置决定。
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ReportKind {
    #[default]
    Status,
    Reply,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ReportPriority {
    #[default]
    Normal,
    /// 排到播报队列最前，用于回答用户和高风险确认。
    Now,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum BrainDecision {
    Allow,
    Deny,
    /// 交给用户处理，不替用户决定。
    Escalate,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectQueryKind {
    Agents,
    Approvals,
    Questions,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum BrainOp {
    /// 列出当前桌面工作空间的全部项目（含休眠未加载项目）。
    Projects,
    /// 按指定项目画布 `area_id` 查询 Agent / 审批 / 问题。
    ProjectQuery {
        area_id: String,
        kind: ProjectQueryKind,
    },
    /// 愿望清单读写（受 Rust 写权限硬守卫）。
    Wish {
        op: super::StaffWishOp,
    },
    /// 知识地图读写与演进（受乐观锁、无环校验与写权限硬守卫）。
    Map {
        op: super::StaffMapOp,
    },
    Task {
        op: super::StaffOp,
    },
    Questions,
    ProposeAnswer {
        target: super::QuestionRef,
        answers: Vec<super::QuestionAnswer>,
        reason: String,
    },
    /// Answer only after host authorization of this exact live question and answer.
    Answer {
        target: super::QuestionRef,
        answers: Vec<super::QuestionAnswer>,
    },
    /// Read an immutable event; does not replay operations or expand read scope.
    Context {
        reference: super::ContextRef,
    },
    Report {
        text: String,
        priority: ReportPriority,
        /// 旧客户端不带该字段，视为 `Status`。
        #[serde(default)]
        kind: ReportKind,
        /// The island report request this reply answers; only a matching reply is spoken.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to: Option<u64>,
        /// Empty means unavailable linkage for legacy reports; never infer a decision.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sources: Vec<super::ContextRef>,
    },
    Approvals,
    Decide {
        approval_id: String,
        decision: BrainDecision,
        reason: String,
    },
    Agents,
    Assign {
        agent: String,
        task: String,
    },
    /// 提议下一步：进入“需要你处理”，用户点“派发”后才派给 `agent`。
    /// `agent` 可以是还没有卡片的 Agent，派发时新建卡片。
    Propose {
        agent: String,
        title: String,
        task: String,
        why: String,
    },
    /// 读某个 Agent 卡片最近的对话。`last` 缺省由 App 决定。
    /// 单会话跨项目下优先通过 `worker`（`dispatch_id`）精确查询，避免跨项目 `card_id` 碰撞。
    History {
        #[serde(default)]
        agent: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worker: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area_id: Option<String>,
        last: Option<u32>,
        grep: Option<String>,
    },
}
