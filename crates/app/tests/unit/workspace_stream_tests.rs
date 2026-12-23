//! 工作空间幕僚流式事件转换与权限拒绝中断空回复检测单测。

use super::*;
use brain::acp::trace::{ToolTrace, TraceItem, TraceKind};
use norma::protocol::{PlanItem, ReplyTrigger, StaffPart, StaffReply, StepStatus};

fn perm_denied(id: &str, name: &str, input: &str) -> TraceItem {
    let mut item = TraceItem::new(TraceKind::Permission, "权限请求：拒绝", input);
    item.tool = Some(Box::new(ToolTrace {
        id: id.into(),
        name: Some(name.into()),
        input: Some(input.into()),
        description: None,
        status: Some("denied".into()),
        path: None,
    }));
    item
}

fn tool_result(id: &str, status: &str) -> TraceItem {
    let mut item = TraceItem::new(TraceKind::ToolResult, id, "");
    item.tool = Some(Box::new(ToolTrace {
        id: id.into(),
        name: None,
        input: None,
        description: None,
        status: Some(status.into()),
        path: None,
    }));
    item
}

/// 场景：模拟 Antigravity 因工具被拒绝触发取消，步骤先收到 `denied` 再收到 `failed`，其余步骤 `failed` 且无正文。
/// 数据构造：构造步骤 1 先 `Permission(denied)` 后 `ToolResult(failed)`、步骤 2 `ToolResult(failed)` 的流式轨迹。
/// 执行过程：经 `trace_to_stream_delta` + `apply_stream_delta` 写入 `StaffReply`，再校验 `empty_failed_turn_error`。
/// 预期结果：
///   - 正断言：步骤 1 保持 `StepStatus::Denied` 不被 `failed` 覆盖；空正文时返回 `staff.turn_denied_interrupted`；
///     无 `Denied` 仅全 `Failed` 且空正文时返回 `staff.response_failed`；
///   - 负断言：存在非空回复、计划/卡片或任意 `Completed` 步骤时返回 `None`。
#[test]
fn empty_turn_with_denied_or_failed_steps_is_marked_failed_and_denied_survives_failed_update() {
    let mut steps = HashMap::new();
    let mut reply = StaffReply::new(1, ReplyTrigger::User);
    for item in [
        perm_denied("c1", "read_file", "/x/norma-brain/SKILL.md"),
        tool_result("c1", "failed"),
        tool_result("c2", "failed"),
    ] {
        if let Some(delta) = trace_to_stream_delta(&item, &mut steps) {
            apply_stream_delta(&mut reply, delta);
        }
    }

    let c1_status = reply.parts.iter().find_map(|p| match p {
        StaffPart::Step { id, status, .. } if id == "c1" => Some(*status),
        _ => None,
    });
    assert_eq!(
        c1_status,
        Some(StepStatus::Denied),
        "被拒绝步骤在收到后续 failed 事件后仍应保持 StepStatus::Denied"
    );
    assert_eq!(
        empty_failed_turn_error(&reply, ""),
        Some(ui::i18n::message("staff.turn_denied_interrupted", &[])),
        "含 Denied 步骤且无正文的回合必须识别为权限拒绝中断"
    );
    assert_eq!(
        empty_failed_turn_error(&reply, "已有回复"),
        None,
        "已有正文的回合不得误判为空失败回合"
    );

    let mut failed_only = StaffReply::new(2, ReplyTrigger::User);
    let mut failed_steps = HashMap::new();
    for item in [tool_result("f1", "failed"), tool_result("f2", "failed")] {
        if let Some(delta) = trace_to_stream_delta(&item, &mut failed_steps) {
            apply_stream_delta(&mut failed_only, delta);
        }
    }
    assert_eq!(
        empty_failed_turn_error(&failed_only, ""),
        Some(ui::i18n::message("staff.response_failed", &[])),
        "无 Denied 但全 Failed 且无正文的回合必须返回通用失败提示"
    );

    let mut with_completed = failed_only.clone();
    if let Some(delta) = trace_to_stream_delta(&tool_result("f3", "completed"), &mut failed_steps) {
        apply_stream_delta(&mut with_completed, delta);
    }
    assert_eq!(
        empty_failed_turn_error(&with_completed, ""),
        None,
        "包含 Completed 步骤时不得判定为空失败回合"
    );

    let mut with_plan = failed_only.clone();
    with_plan.set_plan(vec![PlanItem {
        status: "pending".into(),
        text: "步骤".into(),
    }]);
    assert_eq!(
        empty_failed_turn_error(&with_plan, ""),
        None,
        "包含执行计划时不得判定为空失败回合"
    );

    let mut with_card = failed_only;
    with_card.push_card(StaffPart::Proposal(1));
    assert_eq!(
        empty_failed_turn_error(&with_card, ""),
        None,
        "包含交互卡片时不得判定为空失败回合"
    );
}
