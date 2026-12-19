//! 工作空间常驻幕僚单会话命令端点：`projects`、`project-query`、`wish`、`map`。

use super::NormaEndpointHost;
use gpui::{App, WeakEntity};
use norma::protocol::{
    BrainOp, CardCommand, CardCommandError, CardCommandResult, WireRequest, WireResponse,
};

pub(super) fn handles_request(request: &WireRequest, cx: &App) -> bool {
    match request.command.brain_op() {
        Some(
            BrainOp::Projects
            | BrainOp::ProjectQuery { .. }
            | BrainOp::Wish { .. }
            | BrainOp::Map { .. },
        ) => true,
        Some(BrainOp::Agents | BrainOp::Approvals | BrainOp::Questions) => {
            resolve_host(request, cx).is_some()
        }
        _ => false,
    }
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
    let op = *op;
    let authorized = target
        .update(cx, |app, cx| {
            app.authorize_workspace_brain_op(&token, &op, cx)
        })
        .unwrap_or_else(|_| Err("staff.invalid_source".to_owned()));
    if let Err(code) = authorized {
        let _ = response.send(WireResponse::new(
            id,
            Err(CardCommandError::Unsupported {
                message: crate::app::staff::error_message(code).to_string(),
            }),
        ));
        return;
    }
    let work = target
        .update(cx, |app, cx| app.execute_workspace_staff_op(op, cx))
        .map_err(|_| "staff.invalid_source".to_owned())
        .and_then(|res| res);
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
