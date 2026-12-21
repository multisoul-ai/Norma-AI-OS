//! 宿主按 token 认出调用者，再决定它能不能执行某条命令。纯函数，不依赖 UI。
use super::map_worker_gate::MapWorkerTokens;
use super::policy::{authorize_staff, authorize_workspace_staff_op, Verdict};
use norma::protocol::{BrainOp, StaffMapOp, StaffOp, StaffWishOp, Worker};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

pub use super::map_worker_gate::{
    authorize_map_worker, map_worker_env, MapWorkerBinding, MapWorkerTokens as MapWorkerTokenStore,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BrainRole {
    /// 主大脑和审批助手共用的身份。
    Main,
    Staff,
    /// 单张推进图唯一 ACP Worker 的隔离身份（仅限本 map_id 写图）。
    MapWorker,
}

/// 幕僚 token 的强绑定身份：归属哪个桌面工作空间及其常驻单会话（或旧任务）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StaffBinding {
    pub desktop_workspace_id: String,
    pub session_id: String,
}

/// 幕僚会话的专属 token：每个会话只服务一个工作空间常驻会话或旧任务，
/// 宿主凭 token 识别工作空间与会话身份，避免跨工作空间越权。
#[derive(Clone, Debug, Default)]
pub struct StaffTokens {
    bound: std::sync::Arc<std::sync::Mutex<HashMap<String, StaffBinding>>>,
}

impl StaffTokens {
    /// 为旧任务模式铸一把新 token 并登记；会话结束时 `revoke`。
    pub fn mint(&self, task_id: &str) -> String {
        self.mint_for_workspace("", task_id)
    }

    /// 为工作空间常驻幕僚会话铸一把强绑定 token。
    pub fn mint_for_workspace(&self, desktop_workspace_id: &str, session_id: &str) -> String {
        let token = uuid::Uuid::new_v4().simple().to_string();
        self.bind_workspace(&token, desktop_workspace_id, session_id);
        token
    }

    pub fn bind(&self, token: &str, task_id: &str) {
        self.bind_workspace(token, "", task_id);
    }

    pub fn bind_workspace(&self, token: &str, desktop_workspace_id: &str, session_id: &str) {
        self.map().insert(
            token.to_owned(),
            StaffBinding {
                desktop_workspace_id: desktop_workspace_id.to_owned(),
                session_id: session_id.to_owned(),
            },
        );
    }

    pub fn revoke(&self, token: &str) {
        self.map().remove(token);
    }

    pub fn task_of(&self, token: &str) -> Option<String> {
        self.map()
            .get(token)
            .map(|binding| binding.session_id.clone())
    }

    pub fn binding_of(&self, token: &str) -> Option<StaffBinding> {
        self.map().get(token).cloned()
    }

    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, StaffBinding>> {
        self.bound
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// 一次大脑启动里下发的 token：一个主大脑 token，加按会话铸造的幕僚与推进图 Worker token。
#[derive(Clone, Debug)]
pub struct Tokens {
    main: String,
    staff: StaffTokens,
    map_workers: MapWorkerTokens,
}

impl Tokens {
    pub fn new(main: &str) -> Self {
        Self::with_staff(main, StaffTokens::default())
    }

    pub fn with_staff(main: &str, staff: StaffTokens) -> Self {
        Self {
            main: main.into(),
            staff,
            map_workers: MapWorkerTokens::default(),
        }
    }

    pub fn main(&self) -> &str {
        &self.main
    }

    pub fn mint_for_workspace(&self, desktop_workspace_id: &str, session_id: &str) -> String {
        self.staff
            .mint_for_workspace(desktop_workspace_id, session_id)
    }

    pub fn revoke_staff(&self, token: &str) {
        self.staff.revoke(token);
    }

    pub fn mint_for_map_worker(
        &self,
        desktop_workspace_id: &str,
        map_id: &str,
        run_id: &str,
    ) -> String {
        self.map_workers.mint(desktop_workspace_id, map_id, run_id)
    }

    pub fn revoke_map_worker(&self, token: &str) {
        self.map_workers.revoke(token);
    }

    pub fn map_worker_binding(&self, token: &str) -> Option<MapWorkerBinding> {
        if token.is_empty() {
            None
        } else {
            self.map_workers.binding_of(token)
        }
    }

    /// 幕僚 token 对应的任务/会话 id；主大脑、陌生和空 token 都没有。
    pub fn staff_task(&self, token: &str) -> Option<String> {
        if token.is_empty() {
            None
        } else {
            self.staff.task_of(token)
        }
    }

    /// 幕僚 token 对应的完整工作空间绑定。
    pub fn staff_binding(&self, token: &str) -> Option<StaffBinding> {
        if token.is_empty() {
            None
        } else {
            self.staff.binding_of(token)
        }
    }

    /// 空 token 和陌生 token 都没有角色。
    pub fn role(&self, token: &str) -> Option<BrainRole> {
        if token.is_empty() {
            None
        } else if token == self.main {
            Some(BrainRole::Main)
        } else if self.staff.binding_of(token).is_some() {
            Some(BrainRole::Staff)
        } else if self.map_workers.binding_of(token).is_some() {
            Some(BrainRole::MapWorker)
        } else {
            None
        }
    }
}

/// 宿主此刻知道的状态（兼容旧单任务路径）。
#[derive(Clone, Copy, Debug)]
pub struct GateContext<'a> {
    /// 幕僚当前这一轮正在处理的任务；没有进行中的轮次时为 `None`。
    pub active_task: Option<&'a str>,
    /// 被操作的任务是否已完成，只影响归档。
    pub task_done: bool,
}

/// 工作空间常驻单会话的统一鉴权上下文。
#[derive(Clone, Copy, Debug)]
pub struct WorkspaceGateContext<'a> {
    pub caller_workspace_id: &'a str,
    pub caller_session_id: &'a str,
    pub active_workspace_id: Option<&'a str>,
    pub active_session_id: Option<&'a str>,
    pub workspace_area_ids: &'a [String],
}

/// 工作空间级常驻幕僚统一鉴权：对所有 `BrainOp` 校验活跃回合、工作空间与 `--project <area_id>` 归属。
pub fn authorize_workspace_staff(
    role: BrainRole,
    op: &BrainOp,
    ctx: &WorkspaceGateContext,
) -> Verdict {
    if role == BrainRole::Main {
        return Verdict::Allow;
    }
    let listed = authorize_workspace_staff_op(op);
    if listed != Verdict::Allow {
        return listed;
    }
    let active_matches = ctx.active_workspace_id == Some(ctx.caller_workspace_id)
        && ctx.active_session_id == Some(ctx.caller_session_id);
    if !active_matches {
        return Verdict::Denied {
            code: "staff.denied.inactive_turn",
        };
    }
    if let Some(area_id) = target_area_id(op) {
        if !ctx.workspace_area_ids.iter().any(|id| id == area_id) {
            return Verdict::Denied {
                code: "staff.denied.other_workspace",
            };
        }
    }
    if let BrainOp::Task { op } = op {
        if let Some(task_id) = op.task_id() {
            if !task_id.is_empty() && task_id != ctx.caller_session_id {
                return Verdict::Denied {
                    code: "staff.denied.other_task",
                };
            }
        }
    }
    Verdict::Allow
}

fn target_area_id(op: &BrainOp) -> Option<&str> {
    match op {
        BrainOp::ProjectQuery { area_id, .. } => (!area_id.is_empty()).then_some(area_id.as_str()),
        BrainOp::Wish {
            op: StaffWishOp::Create { area_id, .. },
        } => area_id.as_deref(),
        BrainOp::Wish {
            op: StaffWishOp::Update { area_id, .. },
        } => area_id.as_ref().and_then(|inner| inner.as_deref()),
        BrainOp::Map {
            op: StaffMapOp::Create { payload, .. },
        } => payload.area_id.as_deref(),
        BrainOp::Task {
            op: StaffOp::Assign { area_id, .. } | StaffOp::Propose { area_id, .. },
        } => area_id.as_deref(),
        BrainOp::History { area_id, .. } => area_id.as_deref(),
        _ => None,
    }
}

/// 主大脑不受限制；幕僚必须在白名单内，且 task 命令只能操作当前这一轮的任务。
pub fn authorize(role: BrainRole, op: &BrainOp, context: &GateContext) -> Verdict {
    match role {
        BrainRole::Main => Verdict::Allow,
        BrainRole::Staff => {
            let listed = authorize_staff(op, context.task_done);
            if listed != Verdict::Allow {
                return listed;
            }
            match op {
                BrainOp::Task { op } if op.task_id() != context.active_task => Verdict::Denied {
                    code: "staff.denied.other_task",
                },
                _ => Verdict::Allow,
            }
        }
        BrainRole::MapWorker => Verdict::Denied {
            code: "staff.denied.map_worker_scope",
        },
    }
}

const TOKEN_VAR: &str = "NORMA_BRAIN_TOKEN";

/// 幕僚会话的环境：沿用基础环境，把大脑 token 换成幕僚 token，不留第二份。
/// 没有幕僚 token 时宁可不给任何 token，也不退回主大脑的 token。
pub fn staff_env(base: &[(String, String)], staff_token: Option<&str>) -> Vec<(String, String)> {
    let mut env: Vec<_> = base
        .iter()
        .filter(|(key, _)| key != TOKEN_VAR)
        .cloned()
        .collect();
    env.extend(staff_token.map(|token| (TOKEN_VAR.into(), token.into())));
    env
}

/// history 读的是 Agent 卡片的整段对话：只放行本任务派出过的那张卡。
pub fn history_in_task(task: &norma::protocol::Task, open_card: Option<u64>) -> bool {
    open_card.is_some_and(|card| {
        task.workers
            .iter()
            .any(|worker| worker.card_id == Some(card))
    })
}

/// 工作空间常驻单会话的 history 校验：支持按 `dispatch_id` 或 `(area_id, card_id)` 精确匹配，避免跨项目碰撞。
pub fn history_in_workers(
    workers: &[Worker],
    dispatch_id: Option<&str>,
    open_card: Option<(&str, u64)>,
) -> bool {
    if let Some(dispatch_id) = dispatch_id {
        return workers
            .iter()
            .any(|worker| worker.dispatch_id == dispatch_id);
    }
    open_card.is_some_and(|(area_id, card_id)| {
        workers.iter().any(|worker| {
            worker.card_id == Some(card_id)
                && (worker.area_id.as_deref() == Some(area_id) || worker.area_id.is_none())
        })
    })
}

/// 幕僚主动 report 的限制：旧单任务每 10 分钟 2 条；工作空间常驻单会话每 10 分钟 4 条并去重。
pub const REPORT_WINDOW: Duration = Duration::from_secs(600);
pub const REPORT_LIMIT: usize = 2;
pub const WORKSPACE_REPORT_LIMIT: usize = 4;

/// history 一次最多读几轮。
pub const HISTORY_MAX_LAST: u32 = 20;

/// 幕僚主动 report 的频率上限：每个作用域在窗口内最多 `max` 条，支持按事件键去重。
pub struct ReportLimiter {
    window: Duration,
    max: usize,
    sent: HashMap<String, VecDeque<(Instant, Option<String>)>>,
}

impl ReportLimiter {
    pub fn new(window: Duration, max: usize) -> Self {
        Self {
            window,
            max,
            sent: Default::default(),
        }
    }

    /// 放行时记一次；超出上限返回 false，不记。
    pub fn allow(&mut self, scope_key: &str, now: Instant) -> bool {
        self.allow_inner(scope_key, None, now)
    }

    /// 带去重键的工作空间级上报限流：窗口内相同 `dedup_key` 不重复上报，总数受 `max` 约束。
    pub fn allow_dedup(&mut self, scope_key: &str, dedup_key: &str, now: Instant) -> bool {
        self.allow_inner(scope_key, Some(dedup_key), now)
    }

    fn allow_inner(&mut self, scope_key: &str, dedup_key: Option<&str>, now: Instant) -> bool {
        let sent = self.sent.entry(scope_key.to_owned()).or_default();
        while sent
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) >= self.window)
        {
            sent.pop_front();
        }
        if let Some(key) = dedup_key {
            if sent
                .iter()
                .any(|(_, existing)| existing.as_deref() == Some(key))
            {
                return false;
            }
        }
        if sent.len() >= self.max {
            return false;
        }
        sent.push_back((now, dedup_key.map(str::to_owned)));
        true
    }
}
