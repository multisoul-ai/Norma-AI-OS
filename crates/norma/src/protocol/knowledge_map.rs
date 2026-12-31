//! 知识地图（Wayfinder）、愿望清单与工作空间决策记录协议类型。
//! 拆解与演进由提示词驱动 AI 完成；后台通过本协议提供强校验的原子地图读写接口。

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WishOwner {
    Me,
    #[default]
    Agent,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WishCreator {
    #[default]
    User,
    Staff,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WishStatus {
    #[default]
    Open,
    Done,
    Archived,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Wish {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub owner: WishOwner,
    #[serde(default)]
    pub created_by: WishCreator,
    /// `None` 表示跨多个项目（「多项目」愿望）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name_snapshot: Option<String>,
    #[serde(default)]
    pub status: WishStatus,
    /// 软删除（`Archived`）前的状态，用于恢复时还原 `Open` 或 `Done`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_status: Option<WishStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_id: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MapNodeCategory {
    Research,
    Grilling,
    Prototype,
    #[default]
    Execution,
    Fog,
    Destination,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeActor {
    #[default]
    Ai,
    Hitl,
    Me,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    #[default]
    Pending,
    Ready,
    Running,
    WaitingHitl,
    Done,
    Failed,
    Excluded,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeWorkerState {
    Active,
    FinishedPendingReview,
}

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct MapNodeRef {
    pub map_id: String,
    pub node_id: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionActor {
    #[default]
    Staff,
    User,
    MainBrain,
    Approval,
    Runtime,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MapNode {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub question_or_goal: String,
    pub category: MapNodeCategory,
    pub actor: NodeActor,
    #[serde(default)]
    pub status: NodeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name_snapshot: Option<String>,
    #[serde(default)]
    pub blocked_by: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_proposal_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_ref: Option<(String, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_state: Option<NodeWorkerState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_question_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifact_refs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclusion_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_message_seq: Option<u64>,
    #[serde(default)]
    pub updated_by: DecisionActor,
}

/// 知识地图的「已决结论索引」（`decisions_so_far`）：每完成一个节点记一行摘要。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MapDecisionGist {
    pub node_id: String,
    pub title: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifact_refs: Vec<String>,
    pub resolved_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_message_seq: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct KnowledgeMap {
    #[serde(default)]
    pub delivery: super::Delivery,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_schedule: Option<super::HostSchedule>,
    pub id: String,
    pub wish_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_id: Option<String>,
    pub destination_id: String,
    #[serde(default)]
    pub destination_summary: String,
    #[serde(default)]
    pub notes: String,
    pub revision: u64,
    pub nodes: Vec<MapNode>,
    #[serde(default)]
    pub decisions_so_far: Vec<MapDecisionGist>,
    /// 用户是否已同意由 Norma 持续自动推进本张知识地图（默认 false：建图后先在对话中推决策卡请用户同意）。
    #[serde(default)]
    pub execution_approved: bool,
    /// 用户批准本目标时选定的默认执行智能体（如 `claude` / `codex` / `antigravity`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_agent: Option<String>,
    /// 本推进图绑定的唯一 ACP Worker 静态配置（引擎、模型、思考强度）；高频运行态独立存于 `.worker.json`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_config: Option<super::MapWorkerConfig>,
    pub updated_at_ms: i64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    AutoDispatch,
    ProposalCreated,
    ProposalAdopted,
    ProposalIgnored,
    QuestionAsked,
    QuestionAnswered,
    WorkerStopped,
    PolicyAdded,
    ApprovalMirrored,
    MainBrainMirrored,
    MapMilestone,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionState {
    Pending,
    Resolved,
    #[default]
    Info,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DecisionRecord {
    pub id: String,
    pub at_ms: i64,
    pub desktop_workspace_id: String,
    pub kind: DecisionKind,
    pub actor: DecisionActor,
    #[serde(default)]
    pub state: DecisionState,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_id: Option<String>,
    #[serde(default)]
    pub project_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_ref: Option<MapNodeRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_message_seq: Option<u64>,
    #[serde(default)]
    pub autonomous: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_key: Option<String>,
}

/// UI 按钮触发可见用户消息时附带的结构化意图；聊天界面只展示自然语言文本，
/// `staff_prompt` 据此为模型展开精确的 `wish_id` / `map_id` / `fog_node_id`。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MessageIntent {
    ExplainNode {
        wish_id: String,
        map_id: String,
        node_id: String,
    },
    ChartMap {
        wish_id: String,
    },
    ExpandFog {
        wish_id: String,
        map_id: String,
        fog_node_id: String,
    },
    AttachWish {
        wish_id: String,
    },
    /// 用户在建图决策卡上点击「同意并持续推进」后触发的目标级持续推进意图。
    ApproveMap {
        wish_id: String,
        map_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default_agent: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
    /// 用户在幕僚输入框通过 `/` 显式调用已安装技能。
    InvokeSkill {
        skill_name: String,
        skill_path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wish_id: Option<String>,
    },
}

impl MessageIntent {
    pub fn wish_id(&self) -> Option<&str> {
        match self {
            Self::ExplainNode { wish_id, .. }
            | Self::ChartMap { wish_id }
            | Self::ExpandFog { wish_id, .. }
            | Self::AttachWish { wish_id }
            | Self::ApproveMap { wish_id, .. } => Some(wish_id),
            Self::InvokeSkill { wish_id, .. } => wish_id.as_deref(),
        }
    }
}

impl MapNode {
    /// 仅用于旧图展示和删除保护。保留独立画布卡、人工请求与已有的真实交卷。
    pub fn stale_worker_node(&self, run: Option<&super::MapWorkerRun>) -> bool {
        self.status == NodeStatus::Running
            && self.actor == NodeActor::Ai
            && self.card_ref.is_none()
            && self.pending_question_id.is_none()
            && self.worker_state != Some(NodeWorkerState::FinishedPendingReview)
            && run.is_some_and(|r| !r.status.is_active())
    }

    pub fn protects_wish_from_deletion(&self) -> bool {
        matches!(self.status, NodeStatus::Running | NodeStatus::WaitingHitl)
            || self.worker_state == Some(NodeWorkerState::Active)
    }
}

/// 附着在 `StaffReply` 内的可点击「知识地图已更新」摘要胶囊。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MapUpdateSummary {
    pub wish_id: String,
    pub map_id: String,
    pub api_cmd: String,
    pub rev: u64,
    pub summary: String,
    #[serde(default)]
    pub node_ids: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct WorkspaceProjectSummary {
    pub area_id: String,
    pub name: String,
    pub root: String,
    pub loaded: bool,
    pub active_workers: usize,
    pub pending_questions: usize,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PolicyRule {
    pub id: String,
    pub key: String,
    pub label: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum StaffWishOp {
    List,
    Create {
        owner: WishOwner,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    Update {
        wish_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// `Some(None)` 表示显式改为「多项目」，`None` 表示不修改。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area_id: Option<Option<String>>,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MapNodeInput {
    pub id: String,
    pub title: String,
    #[serde(default, alias = "description", alias = "goal", alias = "question")]
    pub question_or_goal: String,
    pub category: MapNodeCategory,
    #[serde(default)]
    pub actor: NodeActor,
    #[serde(
        default,
        alias = "project",
        alias = "project_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub area_id: Option<String>,
    #[serde(default, alias = "depends_on", alias = "deps")]
    pub blocked_by: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ChartMapPayload {
    #[serde(alias = "summary", alias = "goal", alias = "destination")]
    pub destination_summary: String,
    #[serde(default)]
    pub notes: String,
    #[serde(
        default,
        alias = "project",
        alias = "project_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub area_id: Option<String>,
    pub nodes: Vec<MapNodeInput>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum MapPatchOp {
    SetDestination {
        summary: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    #[serde(alias = "update_notes")]
    SetNotes {
        notes: String,
    },
    UpsertNode {
        node: MapNodeInput,
    },
    SetEdges {
        node_id: String,
        #[serde(default, alias = "depends_on", alias = "deps")]
        blocked_by: Vec<String>,
    },
    RemoveDraftNode {
        node_id: String,
    },
    UpdateSummary {
        node_id: String,
        summary: String,
        #[serde(default)]
        artifact_refs: Vec<String>,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ExpandFogPayload {
    /// 可为空：表示调研后确认无需新增子任务，后端自动把下游接回迷雾前驱并将迷雾结案。
    #[serde(default)]
    pub nodes: Vec<MapNodeInput>,
    #[serde(default)]
    pub exit_node_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution_summary: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum StaffMapOp {
    Get {
        id: String,
    },
    Create {
        wish_id: String,
        payload: ChartMapPayload,
    },
    Patch {
        map_id: String,
        expected_revision: u64,
        ops: Vec<MapPatchOp>,
    },
    ExpandFog {
        map_id: String,
        expected_revision: u64,
        fog_node_id: String,
        payload: ExpandFogPayload,
    },
    SetNodeStatus {
        map_id: String,
        expected_revision: u64,
        node_id: String,
        status: NodeStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        #[serde(default)]
        artifact_refs: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Super 操控本张推进图唯一 ACP Worker（启动、发信/打断、暂停、查状态）。
    Worker {
        action: super::MapWorkerAction,
    },
}
