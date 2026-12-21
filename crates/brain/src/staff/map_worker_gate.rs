//! 推进图唯一 ACP Worker（`BrainRole::MapWorker`）的专属 Token 与最小权限隔离校验。

use super::policy::Verdict;
use norma::protocol::{BrainOp, StaffMapOp};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

const TOKEN_VAR: &str = "NORMA_BRAIN_TOKEN";
const WORKSPACE_VAR: &str = "NORMA_WORKSPACE_ID";

/// ACP MapWorker Token 的强绑定身份：锁定单个工作空间、单张推进图与单次运行实例。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MapWorkerBinding {
    pub desktop_workspace_id: String,
    pub map_id: String,
    pub run_id: String,
}

/// 推进图 Worker 专属 Token 表，生命周期独立于幕僚常驻会话。
#[derive(Clone, Debug, Default)]
pub struct MapWorkerTokens {
    bound: Arc<Mutex<HashMap<String, MapWorkerBinding>>>,
}

impl MapWorkerTokens {
    pub fn mint(&self, desktop_workspace_id: &str, map_id: &str, run_id: &str) -> String {
        let token = format!("mw-{}", uuid::Uuid::new_v4().simple());
        self.map().insert(
            token.clone(),
            MapWorkerBinding {
                desktop_workspace_id: desktop_workspace_id.to_owned(),
                map_id: map_id.to_owned(),
                run_id: run_id.to_owned(),
            },
        );
        token
    }

    pub fn revoke(&self, token: &str) {
        self.map().remove(token);
    }

    pub fn binding_of(&self, token: &str) -> Option<MapWorkerBinding> {
        self.map().get(token).cloned()
    }

    fn map(&self) -> MutexGuard<'_, HashMap<String, MapWorkerBinding>> {
        self.bound
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// 校验 `BrainRole::MapWorker` 的每一条 `norma brain` 命令：
/// 仅允许对本 `map_id` 读写推进图、只读 `projects` 与受限 `report`；严格拦截跨图写与再派发。
pub fn authorize_map_worker(
    op: &BrainOp,
    binding: &MapWorkerBinding,
    active_run_id: Option<&str>,
) -> Verdict {
    if active_run_id != Some(binding.run_id.as_str()) {
        return Verdict::Denied {
            code: "staff.denied.inactive_turn",
        };
    }
    match op {
        BrainOp::Projects | BrainOp::Report { .. } => Verdict::Allow,
        BrainOp::Map { op } => match op {
            StaffMapOp::Get { id } if id == &binding.map_id => Verdict::Allow,
            StaffMapOp::Patch { map_id, .. }
            | StaffMapOp::ExpandFog { map_id, .. }
            | StaffMapOp::SetNodeStatus { map_id, .. }
                if map_id == &binding.map_id =>
            {
                Verdict::Allow
            }
            StaffMapOp::Get { .. }
            | StaffMapOp::Patch { .. }
            | StaffMapOp::ExpandFog { .. }
            | StaffMapOp::SetNodeStatus { .. } => Verdict::Denied {
                code: "staff.denied.other_map",
            },
            StaffMapOp::Create { .. } | StaffMapOp::Worker { .. } => Verdict::Denied {
                code: "staff.denied.map_worker_scope",
            },
        },
        _ => Verdict::Denied {
            code: "staff.denied.map_worker_scope",
        },
    }
}

/// 构造 ACP MapWorker 子进程环境：注入专属 `NORMA_BRAIN_TOKEN` 与 `NORMA_WORKSPACE_ID` 以支持后台跨工作空间路由。
pub fn map_worker_env(
    base: &[(String, String)],
    worker_token: &str,
    desktop_workspace_id: &str,
) -> Vec<(String, String)> {
    let mut env: Vec<_> = base
        .iter()
        .filter(|(key, _)| key != TOKEN_VAR && key != WORKSPACE_VAR)
        .cloned()
        .collect();
    env.push((TOKEN_VAR.into(), worker_token.into()));
    env.push((WORKSPACE_VAR.into(), desktop_workspace_id.into()));
    env
}
