use super::workspace_state::WorkspaceStaffState;
use norma::protocol::{Wish, WishStatus};

/// 将 A、B 两个建图请求合并为一轮。写消息期间和生成期间同时保护两者，
/// 写入失败的 C 只释放自己，结束后允许再次操作 A 和 B。
#[test]
fn wish_guard_spans_message_append_and_merged_turn() {
    let mut ws = WorkspaceStaffState::default();
    ws.wish_turn.next = vec!["a".into(), "b".into()];
    let first = ws.wish_turn.begin(Some("a"));
    let failed = ws.wish_turn.begin(Some("c"));
    assert!(
        ws.wish_running_protection("b").is_some(),
        "写入也保护第二项"
    );
    assert!(
        ws.wish_running_protection("c").is_some(),
        "并发写入独立保护"
    );
    ws.wish_turn.finish(&failed, false);
    assert!(ws.wish_running_protection("c").is_none(), "失败后解除");
    ws.wish_turn.finish(&first, true);
    assert!(ws.wish_running_protection("a").is_some(), "生成中保护首项");
    assert!(ws.wish_running_protection("b").is_some(), "生成中保护次项");
    ws.wish_turn.active.clear();
    assert!(ws.wish_running_protection("b").is_none(), "结束后放行");
}

/// 选中 B，通过决策记录查看 A 的图。A 删除期间拒绝派发，收到快照后
/// 清理 A 的图和节点，仍然保留 B。恢复为开放状态后允许重新派发。
#[test]
fn wish_delete_blocks_dispatch_and_clears_only_stale_map() {
    let mut ws = WorkspaceStaffState::default();
    let wish = |id: &str, map: Option<&str>| -> Wish {
        serde_json::from_value(serde_json::json!({
            "id":id,"title":id,"owner":"agent","status":"open","map_id":map,
            "created_at_ms":0,"updated_at_ms":0
        }))
        .expect("构造愿望")
    };
    let mut wishes = vec![wish("a", Some("ma")), wish("b", None)];
    ws.apply_wishes_snapshot(wishes.clone(), 1);
    ws.focused_wish_id = Some("b".into());
    ws.focused_map_id = Some("ma".into());
    ws.selected_node_id = Some("node".into());
    ws.deleting_wish_id = Some("a".into());
    assert!(ws.is_map_wish_archived("ma"), "正在删除时不能派发");
    ws.deleting_wish_id = None;
    assert!(!ws.is_map_wish_archived("ma"), "写入失败后解除保护");
    wishes[0].status = WishStatus::Archived;
    ws.apply_wishes_snapshot(wishes, 2);
    assert_eq!(ws.focused_wish_id.as_deref(), Some("b"), "保留选中项");
    assert_eq!(ws.focused_map_id, None, "移除已删图焦点");
    assert_eq!(ws.selected_node_id, None, "清除已删图节点");
    assert!(ws.is_map_wish_archived("ma"), "已删除时不能派发");
}

/// A 的写入尚未结束时又提交恢复，切换到 B 后旧队列应继续持久化，
/// 但已选愿望、旧回合和确认弹窗不能出现在新工作空间。
#[test]
fn wish_writes_survive_workspace_switch_without_leaking_focus() {
    use super::workspace_state::PendingWishOp;
    let mut ws = WorkspaceStaffState::default();
    ws.reset_for_workspace(Some("a".into()));
    ws.focused_wish_id = Some("old".into());
    ws.wish_op_running = Some(std::sync::Arc::new(()));
    ws.pending_wish_ops.push_back(PendingWishOp::Restore {
        ws_id: "a".into(),
        wish_id: "old".into(),
    });
    ws.reset_for_workspace(Some("b".into()));
    assert!(ws.wish_op_running.is_some(), "保留串行写入标识");
    assert_eq!(
        ws.deleting_wish_id, None,
        "切换工作空间后不得携带旧工作空间的 deleting_wish_id"
    );
    assert!(
        matches!(ws.pending_wish_ops.front(), Some(PendingWishOp::Restore { ws_id, .. }) if ws_id == "a"),
        "恢复应写入原工作空间"
    );
    assert!(ws.focused_wish_id.is_none(), "不能带入旧焦点");
    assert!(ws.wish_delete_confirm.is_none(), "不能带入旧确认框");
}

/// 打开删除确认弹窗后，若并发快照更新了该愿望，应关闭过期确认框并保留变更提示文案，不得静默吞掉。
#[test]
fn snapshot_mutation_closes_stale_delete_confirm_and_sets_error() {
    let mut ws = WorkspaceStaffState::default();
    let mut wish: Wish = serde_json::from_value(serde_json::json!({
        "id": "w1", "title": "旧标题", "owner": "agent", "status": "open",
        "created_at_ms": 0, "updated_at_ms": 0
    }))
    .expect("构造愿望");
    ws.apply_wishes_snapshot(vec![wish.clone()], 1);
    ws.wish_delete_confirm = Some(wish.clone());
    wish.title = "新标题".into();
    ws.wish_error = None;
    assert!(
        ws.apply_wishes_snapshot(vec![wish], 2),
        "更高版本号快照应生效"
    );
    assert!(
        ws.wish_delete_confirm.is_none(),
        "愿望变化后必须关闭过期的删除确认弹窗"
    );
    assert!(
        ws.wish_error.is_some(),
        "关闭过期删除确认弹窗时必须保留 delete_changed 提示"
    );
}
