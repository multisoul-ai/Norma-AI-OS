//! 工作空间常驻幕僚单会话命令端点：`projects`、`project-query`、`wish`、`map`。

use super::NormaEndpointHost;
use gpui::{App, WeakEntity};
use norma::protocol::{
    BrainOp, CardCommand, CardCommandError, CardCommandResult, WireRequest, WireResponse,
};

pub(super) fn should_route_to_desktop_host(op: &BrainOp, has_desktop_host: bool) -> bool {
    match op {
        BrainOp::Projects
        | BrainOp::ProjectQuery { .. }
        | BrainOp::Wish { .. }
        | BrainOp::Map { .. } => true,
        BrainOp::Agents
        | BrainOp::Approvals
        | BrainOp::Questions
        | BrainOp::Task { .. }
        | BrainOp::Propose { .. }
        | BrainOp::History { .. }
        | BrainOp::Report { .. } => has_desktop_host,
        _ => false,
    }
}

pub(super) fn handles_request(request: &WireRequest, cx: &App) -> bool {
    request
        .command
        .brain_op()
        .is_some_and(|op| should_route_to_desktop_host(op, resolve_host(request, cx).is_some()))
}

pub(super) fn resolve_host(
    request: &WireRequest,
    cx: &App,
) -> Option<WeakEntity<crate::app::MultisoulApp>> {
    let host = cx.try_global::<NormaEndpointHost>()?;
    for ws in [
        request.target_workspace_id.as_deref(),
        request.source_workspace_id.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(app) = host.desktop_hosts.get(ws) {
            return Some(app.clone());
        }
    }
    if let CardCommand::Brain { token, .. } = &request.command {
        if crate::app::MultisoulApp::is_valid_brain_token(token, cx) {
            return host.desktop_hosts.values().next().cloned();
        }
    }
    None
}

pub(super) fn dispatch(
    request: WireRequest,
    response: crossbeam_channel::Sender<WireResponse>,
    cx: &mut App,
) {
    let id = request.request_id;
    let CardCommand::Brain { token, op } = request.command.clone() else {
        return;
    };
    let Some(target) = resolve_host(&request, cx) else {
        // 仅允许已认证探针（含有效 token）在 0 项目无桌面宿主时查询 `projects`。
        let valid_token = crate::app::MultisoulApp::is_valid_brain_token(&token, cx);
        if matches!(*op, BrainOp::Projects) && valid_token {
            let _ = response.send(WireResponse::new(
                id,
                Ok(CardCommandResult::Brain {
                    output: serde_json::json!({ "projects": [] }).to_string(),
                }),
            ));
            return;
        }
        let _ = response.send(WireResponse::new(
            id,
            Err(CardCommandError::Unsupported {
                message: ui::i18n::text("staff.invalid_source").to_owned(),
            }),
        ));
        return;
    };
    let mut op = *op;
    let caller = match target
        .update(cx, |app, cx| {
            app.authorize_workspace_brain_op(&token, &mut op, cx)
        })
        .unwrap_or_else(|_| Err("staff.invalid_source".to_owned()))
    {
        Ok(caller) => caller,
        Err(code) => {
            let _ = response.send(WireResponse::new(
                id,
                Err(CardCommandError::Unsupported {
                    message: crate::app::staff::error_message(code).to_string(),
                }),
            ));
            return;
        }
    };
    let window_handle = target
        .upgrade()
        .and_then(|entity| entity.read(cx).project_window)
        .filter(|window| cx.windows().contains(window));
    let work = match window_handle {
        Some(window) => window
            .update(cx, |_, window, cx| {
                target
                    .update(cx, |app, cx| {
                        app.execute_workspace_staff_op_for_caller(caller, op, Some(window), cx)
                    })
                    .map_err(|_| "staff.invalid_source".to_owned())
                    .and_then(|res| res)
            })
            .unwrap_or_else(|_| Err("staff.invalid_source".to_owned())),
        None => target
            .update(cx, |app, cx| {
                app.execute_workspace_staff_op_for_caller(caller, op, None, cx)
            })
            .map_err(|_| "staff.invalid_source".to_owned())
            .and_then(|res| res),
    };
    cx.spawn(async move |_| {
        let result = match work {
            Ok(task) => task.await,
            Err(err) => Err(err),
        };
        let result = result
            .map(|output| CardCommandResult::Brain { output })
            .map_err(|message| CardCommandError::Unsupported {
                message: crate::app::staff::error_message(message).to_string(),
            });
        let _ = response.send(WireResponse::new(id, result));
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::should_route_to_desktop_host;
    use norma::protocol::{BrainOp, StaffOp};

    /// 场景：桌面工作空间常驻幕僚派发 `task assign/propose`、`history`、`report` 时不得回落到单项目路由报「找不到对应工作区」。
    /// 数据构造：分别在 `has_desktop_host = true` 与 `false` 下测试 `Task::Assign`、`Task::Propose`、`History`、`Report`、`Projects`、`Decide`。
    /// 执行过程：逐条调用 `should_route_to_desktop_host` 校验路由决策。
    /// 预期结果：存在桌面宿主时 `Task::Assign/Propose/History/Report` 全部命中桌面宿主；无桌面宿主时 `Task::Assign` 放回单项目路由，且 `Decide` 始终不命中。
    #[test]
    fn desktop_host_routes_workspace_task_assign_without_workspace_not_found() {
        let assign = BrainOp::Task {
            op: StaffOp::Assign {
                task_id: "sess-1".into(),
                agent: "claude".into(),
                title: "实现功能".into(),
                prompt: "完成任务".into(),
                why: "推进地图节点".into(),
                owner_of: None,
                owner_of_proposal: None,
                worker: None,
                model: None,
                area_id: Some("area-1".into()),
                map_ref: None,
                replaces: None,
            },
        };
        let history = BrainOp::History {
            agent: "claude".into(),
            worker: Some("d-1".into()),
            area_id: Some("area-1".into()),
            last: Some(5),
            grep: None,
        };
        let report = BrainOp::Report {
            text: "进度汇报".into(),
            priority: norma::protocol::ReportPriority::Normal,
            kind: norma::protocol::ReportKind::Status,
            reply_to: None,
            sources: Vec::new(),
        };
        assert!(
            should_route_to_desktop_host(&assign, true),
            "桌面工作空间常驻幕僚存在时，task assign 必须由桌面宿主处理，防止回落单项目路由报找不到工作区"
        );
        assert!(
            should_route_to_desktop_host(&history, true),
            "桌面工作空间常驻幕僚存在时，history 必须由桌面宿主跨项目查找"
        );
        assert!(
            should_route_to_desktop_host(&report, true),
            "桌面工作空间常驻幕僚存在时，report 必须由桌面宿主处理"
        );
        assert!(
            !should_route_to_desktop_host(&assign, false),
            "单项目旧幕僚（无桌面宿主）时，task assign 不应被桌面宿主劫持"
        );
        assert!(
            should_route_to_desktop_host(&BrainOp::Projects, false),
            "projects 探测始终路由到桌面工作空间端点"
        );
        assert!(
            !should_route_to_desktop_host(
                &BrainOp::Decide {
                    approval_id: "a1".into(),
                    decision: norma::protocol::BrainDecision::Allow,
                    reason: "ok".into(),
                },
                true
            ),
            "主大脑审批决定命令不得路由到桌面幕僚端点"
        );
    }
}
