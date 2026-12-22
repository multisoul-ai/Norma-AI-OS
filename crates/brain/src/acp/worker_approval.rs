//! 只在本轮 Worker 会话内处理单次授权。已显示的卡片与新请求共用结算路径。
use super::{
    History, PermissionHost, WorkerPermissionDecision, WorkerPermissionReply,
    WorkerPermissionRequest, HOST_WAIT_TIMEOUT,
};
use crate::acp::permission::pick_kind;
use crate::acp::trace::{TraceItem, TraceKind};
use crate::acp::wire::Rpc;
use crate::acp::worker_policy::{denied_request_key, needs_reservation};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

const DECLINED: &str = "staff.map_worker.request_declined";
const LOST: &str = "staff.map_worker.request_disconnected";
const EXPIRED: &str = "staff.map_worker.request_timeout";

#[derive(Clone, Copy, Eq, PartialEq)]
enum Grant {
    Waiting,
    Manual,
    Autonomous,
}

pub(super) struct PendingPermission {
    user: Option<(String, Receiver<WorkerPermissionReply>)>,
    tool: String,
    fingerprint: String,
    reservation: Option<String>,
    rpc_id: Value,
    allow_option: String,
    reject_option: Option<String>,
    deadline: Instant,
    grant: Grant,
}

impl PermissionHost {
    fn prepare(&self, rpc_id: &Value, params: &Value, tool: &str) -> Option<PendingPermission> {
        let call = &params["toolCall"];
        let allow_option = pick_kind(params, &["allow_once"])?;
        let fingerprint = format!(
            "{:x}",
            Sha256::digest(denied_request_key(&call["rawInput"], &call["locations"]))
        );
        if self
            .history
            .as_ref()
            .is_some_and(|check| !check(&fingerprint, false))
            || self.rejected.contains(&fingerprint)
            || self.pending.iter().any(|p| p.fingerprint == fingerprint)
        {
            return None;
        }
        Some(PendingPermission {
            user: None,
            tool: tool.into(),
            fingerprint,
            reservation: None,
            rpc_id: rpc_id.clone(),
            allow_option,
            reject_option: pick_kind(params, &["reject_once"]),
            deadline: Instant::now() + HOST_WAIT_TIMEOUT,
            grant: Grant::Waiting,
        })
    }

    pub(in crate::acp) fn queue_autonomous(
        &mut self,
        rpc_id: &Value,
        params: &Value,
        tool: &str,
        decision: WorkerPermissionDecision,
    ) -> bool {
        let Some(mut request) = self.prepare(rpc_id, params, tool) else {
            return false;
        };
        request.reservation = match decision {
            WorkerPermissionDecision::AllowOnce { key } => Some(key),
            WorkerPermissionDecision::AskUser { .. } | WorkerPermissionDecision::AutoAllow => None,
        };
        self.pending.push(request);
        true
    }

    pub(crate) fn open(
        &mut self,
        rpc_id: &Value,
        params: &Value,
        tool: &str,
        summary: &str,
        reason: &str,
    ) -> bool {
        let Some(mut request) = self.prepare(rpc_id, params, tool) else {
            return false;
        };
        let req_id = format!("perm-{}", uuid::Uuid::new_v4().simple());
        let rx = (self.broker)(WorkerPermissionRequest {
            request_id: req_id.clone(),
            map_id: self.map_id.clone(),
            tool: tool.to_owned(),
            summary: summary.to_owned(),
            reason: if reason.contains("无法解析") || reason.contains("工作目录不明确") {
                "staff.map_worker.command_review"
            } else if reason.contains("路径")
                || reason.contains("白名单")
                || reason.contains("目录外")
            {
                "staff.map_worker.path_review"
            } else {
                "staff.map_worker.scope_review"
            }
            .to_owned(),
        });
        request.user = Some((req_id, rx));
        request.reservation = request.manual_key(params);
        self.pending.push(request);
        true
    }

    pub(super) fn collect_permissions(
        &mut self,
        cancel: &AtomicBool,
        closing: bool,
        reason: &mut Option<&'static str>,
    ) {
        let active = self.autonomous();
        for item in &mut self.pending {
            match item.poll(active, cancel, closing) {
                Ok(grant) => item.grant = grant,
                Err(stop) => {
                    if stop == DECLINED {
                        item.record_denial(&mut self.rejected, &self.history);
                    }
                    *reason = Some(stop);
                }
            }
        }
    }

    pub(super) fn reply_permissions(
        &mut self,
        conn: &mut dyn Rpc,
        cancel: &AtomicBool,
        reason: &mut Option<&'static str>,
        sink: &mut dyn FnMut(TraceItem),
    ) -> bool {
        let mut failed = false;
        for mut item in std::mem::take(&mut self.pending) {
            if item.grant == Grant::Waiting && reason.is_none() {
                self.pending.push(item);
                continue;
            }
            if reason.is_none() {
                if let Err(stop) = self.validate(&mut item, cancel) {
                    if stop == DECLINED {
                        item.record_denial(&mut self.rejected, &self.history);
                    }
                    *reason = Some(stop);
                }
            }
            let allowed = reason.is_none();
            let option = if allowed {
                Some(&item.allow_option)
            } else {
                item.reject_option.as_ref()
            };
            let result = option
                .map(|opt| json!({"outcome":{"outcome":"selected","optionId":opt}}))
                .unwrap_or_else(|| json!({"outcome":{"outcome":"cancelled"}}));
            if conn.respond(&item.rpc_id, result).is_err() {
                failed = true;
                *reason = Some(LOST);
            } else if allowed && item.grant == Grant::Autonomous {
                sink(TraceItem::new(
                    TraceKind::Permission,
                    "staff.map_worker.full_allowed",
                    item.tool,
                ));
            }
            if let (Some(close), Some((id, _))) = (&self.closed, item.user) {
                close(id, allowed && !failed);
            }
        }
        failed
    }

    fn validate(
        &mut self,
        item: &mut PendingPermission,
        cancel: &AtomicBool,
    ) -> Result<(), &'static str> {
        if let Some(key) = &item.reservation {
            if cancel.load(Ordering::Acquire)
                || (item.grant == Grant::Autonomous && !self.autonomous())
            {
                return Err(LOST);
            }
            if !self.claim(key) {
                return Err("staff.map_worker.once_only");
            }
        }
        // 持久化占位可能阻塞。回复前再检查用户是否拒绝、撤权或取消。
        if item.grant == Grant::Autonomous {
            item.grant = item.poll(self.autonomous(), cancel, false)?;
            if item.grant == Grant::Waiting {
                return Err(LOST);
            }
        }
        item.check_time(cancel, false)
    }
}

impl PendingPermission {
    fn manual_key(&self, params: &Value) -> Option<String> {
        needs_reservation(&params["toolCall"]).then(|| format!("manual:{}", self.fingerprint))
    }

    fn record_denial(
        &self,
        rejected: &mut std::collections::BTreeSet<String>,
        history: &Option<History>,
    ) {
        rejected.insert(self.fingerprint.clone());
        if let Some(save) = history {
            save(&self.fingerprint, true);
        }
    }

    fn check_time(&self, cancel: &AtomicBool, closing: bool) -> Result<(), &'static str> {
        if Instant::now() >= self.deadline {
            return Err(EXPIRED);
        }
        if closing || cancel.load(Ordering::Acquire) {
            return Err(LOST);
        }
        Ok(())
    }

    fn poll(
        &self,
        active: bool,
        cancel: &AtomicBool,
        closing: bool,
    ) -> Result<Grant, &'static str> {
        self.check_time(cancel, closing)?;
        if let Some((_, rx)) = &self.user {
            match rx.try_recv() {
                Ok(reply) if reply.allowed => return Ok(Grant::Manual),
                Ok(_) => return Err(DECLINED),
                Err(TryRecvError::Disconnected) => return Err(LOST),
                Err(TryRecvError::Empty) if !active => return Ok(Grant::Waiting),
                Err(TryRecvError::Empty) => (),
            }
        }
        active.then_some(Grant::Autonomous).ok_or(LOST)
    }
}
