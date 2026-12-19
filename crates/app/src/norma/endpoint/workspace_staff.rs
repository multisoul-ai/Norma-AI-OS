//! 工作空间常驻幕僚单会话命令端点：`projects`、`project-query`、`wish`、`map`。

use super::NormaEndpointHost;
use gpui::{App, WeakEntity};
use norma::protocol::{
    BrainOp, CardCommand, CardCommandError, CardCommandResult, WireRequest, WireResponse,
};

pub(super) fn handles(op: Option<&BrainOp>) -> bool {
    matches!(
        op,
        Some(
            BrainOp::Projects
                | BrainOp::ProjectQuery { .. }
                | BrainOp::Wish { .. }
                | BrainOp::Map { .. }
        )
    )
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
    host.desktop_hosts.values().next().cloned()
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
        // 0 项目且桌面窗口未注册时，对只读自检 `projects` 返回空列表。
        if matches!(*op, BrainOp::Projects) {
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
