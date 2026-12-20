//! 愿望行删除/恢复 UI 状态协调、并发版本号防回退、运行中保护与跨浅深色交互状态反馈单元测试。

use super::appearance::derive_staff_theme;
use super::wish_menu::wish_menu_trigger_tokens;
use super::wish_state::WishRunningReason;
use super::workspace_state::{
    NodeDispatchConfirm, WishCompleteConfirm, WishFilter, WorkspaceStaffState,
};
use brain::session_store::StaffSessionMeta;
use norma::protocol::{
    DecisionActor, KnowledgeMap, MapNode, MapNodeCategory, MapNodeRef, NodeActor, NodeStatus, Wish,
    WishCreator, WishOwner, WishStatus, Worker, WorkerFailure, WorkerOutcome, WorkerPhase,
};
use ui::ThemeId;

fn mk_wish(id: &str, owner: WishOwner, status: WishStatus, map_id: Option<&str>) -> Wish {
    Wish {
        id: id.into(),
        title: format!("愿望 {id}"),
        note: None,
        owner,
        created_by: WishCreator::User,
        area_id: Some("area-a".into()),
        project_name_snapshot: Some("Norma".into()),
        status,
        previous_status: None,
        map_id: map_id.map(str::to_owned),
        created_at_ms: 100,
        updated_at_ms: 100,
    }
}

fn mk_map(map_id: &str, wish_id: &str, node_status: NodeStatus) -> KnowledgeMap {
    KnowledgeMap {
        id: map_id.into(),
        wish_id: wish_id.into(),
        area_id: Some("area-a".into()),
        destination_id: "dest".into(),
        destination_summary: format!("终点 {map_id}"),
        notes: String::new(),
        revision: 1,
        decisions_so_far: Vec::new(),
        execution_approved: false,
        default_agent: None,
        updated_at_ms: 100,
        nodes: vec![
            MapNode {
                id: "n1".into(),
                title: "执行节点".into(),
                question_or_goal: String::new(),
                category: MapNodeCategory::Execution,
                actor: NodeActor::Ai,
                status: node_status,
                area_id: Some("area-a".into()),
                project_name_snapshot: Some("Norma".into()),
                blocked_by: Vec::new(),
                pending_proposal_id: None,
                dispatch_id: None,
                card_ref: None,
                worker_state: None,
                pending_question_id: None,
                failure_reason: None,
                resolution_summary: None,
                artifact_refs: Vec::new(),
                exclusion_reason: None,
                anchor_message_seq: None,
                updated_by: DecisionActor::Staff,
            },
            MapNode {
                id: "dest".into(),
                title: "终点".into(),
                question_or_goal: String::new(),
                category: MapNodeCategory::Destination,
                actor: NodeActor::Hitl,
                status: NodeStatus::Pending,
                area_id: Some("area-a".into()),
                project_name_snapshot: Some("Norma".into()),
                blocked_by: vec!["n1".into()],
                pending_proposal_id: None,
                dispatch_id: None,
                card_ref: None,
                worker_state: None,
                pending_question_id: None,
                failure_reason: None,
                resolution_summary: None,
                artifact_refs: Vec::new(),
                exclusion_reason: None,
                anchor_message_seq: None,
                updated_by: DecisionActor::Staff,
            },
        ],
    }
}

/// 场景：验证删除未选中项、选中项与最后一项时的焦点迁移、关联推进图保留，以及恢复后的筛选/折叠/焦点还原。
/// 数据构造：构造 3 条活跃愿望（w1 含 m1、w2 个人未建图、w3 含 m3），并将 m1 与 m3 载入 `maps`。
/// 执行过程：
///   1. 选中 w1 时删除 w2（未选中项）→ 验证焦点保持在 w1/m1；
///   2. 选中 w1 且附着到输入框时删除 w1 → 验证焦点按可见顺序切到 w3/m3 且清空附着；
///   3. 删除最后一项 w3 → 验证焦点与默认推进图均清空但 m1/m3 仍保留在 `maps`；
///   4. 恢复已完成的 w3（当前处于 `Me` 筛选）→ 验证自动切回 `All`、展开已完成区并重连 m3。
/// 预期结果：所有选中态、空态、保留推进图与恢复可见性断言均满足。
#[test]
fn wish_delete_and_restore_reconcile_selection_last_item_and_preserved_maps() {
    let mut ws = WorkspaceStaffState::default();
    ws.maps
        .insert("m1".into(), mk_map("m1", "w1", NodeStatus::Ready));
    ws.maps
        .insert("m3".into(), mk_map("m3", "w3", NodeStatus::Ready));
    ws.wishes = vec![
        mk_wish("w1", WishOwner::Agent, WishStatus::Open, Some("m1")),
        mk_wish("w2", WishOwner::Me, WishStatus::Open, None),
        mk_wish("w3", WishOwner::Agent, WishStatus::Open, Some("m3")),
    ];
    ws.focused_wish_id = Some("w1".into());
    ws.focused_map_id = Some("m1".into());
    ws.selected_node_id = Some("n1".into());

    // 1. 删除非选中项 w2：不影响当前 w1/m1/n1 选中态。
    let order1 = ws.visible_active_wish_ids();
    ws.wishes[1].status = WishStatus::Archived;
    ws.reconcile_after_wish_deleted("w2", None, &order1, false);
    assert_eq!(
        ws.focused_wish_id.as_deref(),
        Some("w1"),
        "删除未选中愿望不应改变当前焦点"
    );
    assert_eq!(
        ws.selected_node_id.as_deref(),
        Some("n1"),
        "删除未选中愿望不应清空当前地图节点选择"
    );

    // 2. 删除当前选中且已附着输入框的 w1：焦点迁移到相邻项 w3/m3，清空附着与节点选中。
    ws.attached_wish_id = Some("w1".into());
    let order2 = ws.visible_active_wish_ids();
    ws.wishes[0].status = WishStatus::Archived;
    ws.reconcile_after_wish_deleted("w1", Some("m1"), &order2, true);
    assert_eq!(
        ws.focused_wish_id.as_deref(),
        Some("w3"),
        "删除选中项应迁移焦点到下一活跃愿望"
    );
    assert_eq!(
        ws.focused_map_id.as_deref(),
        Some("m3"),
        "迁移焦点后应同步切换到新焦点的推进图"
    );
    assert_eq!(
        ws.attached_wish_id, None,
        "删除已附着愿望必须清空输入框附着"
    );
    assert_eq!(ws.selected_node_id, None, "切换焦点后应清空旧地图节点选择");
    assert!(
        ws.maps.contains_key("m1"),
        "软删除愿望后关联推进图 m1 必须保留"
    );

    // 3. 删除最后一项 w3：焦点与默认推进图均清空进入空态，但 m3 仍保留。
    let order3 = ws.visible_active_wish_ids();
    ws.wishes[2].status = WishStatus::Archived;
    ws.reconcile_after_wish_deleted("w3", Some("m3"), &order3, true);
    assert_eq!(
        ws.focused_wish_id, None,
        "删除最后一项后 focused_wish_id 必须为空"
    );
    assert_eq!(
        ws.focused_map_id, None,
        "删除最后一项后 focused_map_id 必须为空"
    );
    assert!(
        ws.focused_wish().is_none(),
        "无活跃愿望时 focused_wish 必须返回 None"
    );
    assert!(
        ws.focused_map().is_none(),
        "仅存已删除愿望的推进图时，focused_map 不应默认回显已删愿望的地图"
    );
    assert!(
        ws.maps.contains_key("m3"),
        "删除最后一项后 m3 仍必须保留在内存中供历史记录定位或恢复使用"
    );

    // 4. 在仅看「我的」筛选下恢复已完成的 Agent 愿望 w3：自动切回 All、展开已完成区并重连 m3。
    ws.wish_filter = WishFilter::Me;
    ws.wish_completed_open = false;
    ws.wishes[2].status = WishStatus::Done;
    let restored = ws.wishes[2].clone();
    ws.reconcile_after_wish_restored(&restored);
    assert_eq!(
        ws.wish_filter,
        WishFilter::All,
        "恢复被当前筛选隐藏的愿望时应切回 All 以确保立即可见"
    );
    assert!(
        ws.wish_completed_open,
        "恢复已完成愿望时应自动展开已完成折叠区"
    );
    assert_eq!(
        ws.focused_wish_id.as_deref(),
        Some("w3"),
        "恢复后应聚焦已恢复愿望"
    );
    assert_eq!(
        ws.focused_map_id.as_deref(),
        Some("m3"),
        "恢复后应重新关联原推进图 m3"
    );
}

/// 场景：验证并发回写版本号单调性防止旧快照覆盖新删除结果，并同步清理失效附着与弹窗状态。
/// 数据构造：先写入 version=5 的已删除快照，再模拟迟到的 version=4 旧快照（其中 w1 仍为 Open）。
/// 执行过程：连续调用 `apply_wishes_snapshot`。
/// 预期结果：version=5 生效且清理了 `attached_wish_id` 与 `wish_complete_confirm`；迟到的 version=4 返回 `false` 且不复活 w1。
#[test]
fn stale_wishes_snapshot_cannot_overwrite_newer_delete() {
    let mut ws = WorkspaceStaffState::default();
    ws.attached_wish_id = Some("w1".into());
    ws.wish_complete_confirm = Some(WishCompleteConfirm {
        wish_id: "w1".into(),
        wish_title: "愿望 w1".into(),
        running_workers: 1,
    });

    let applied_new = ws.apply_wishes_snapshot(
        vec![mk_wish("w1", WishOwner::Agent, WishStatus::Archived, None)],
        5,
    );
    assert!(applied_new, "更高版本号快照必须生效");
    assert_eq!(ws.wishes[0].status, WishStatus::Archived, "w1 应为已删除");
    assert_eq!(
        ws.attached_wish_id, None,
        "快照中已删除的愿望不得继续保持附着态"
    );
    assert!(
        ws.wish_complete_confirm.is_none(),
        "快照中已删除的愿望应关闭残留完成确认框"
    );

    let applied_stale = ws.apply_wishes_snapshot(
        vec![mk_wish("w1", WishOwner::Agent, WishStatus::Open, None)],
        4,
    );
    assert!(!applied_stale, "旧版本号并发回写必须被忽略");
    assert_eq!(
        ws.wishes[0].status,
        WishStatus::Archived,
        "旧快照不得复活已被删除的愿望"
    );
}

/// 场景：验证四类运行中保护信号（运行/待答节点、未结束活跃 Worker、待派发队列、当前幕僚回合）均可准确识别。
/// 数据构造：1 条绑定 m1 的愿望，逐一开启与关闭 4 类运行态。
/// 执行过程：分别调用 `wish_running_protection`。
/// 预期结果：任一运行态存在时返回对应 `Some(...)`，全部空闲时返回 `None`。
#[test]
fn wish_running_protection_detects_all_active_work_signals() {
    let mut ws = WorkspaceStaffState::default();
    ws.wishes = vec![mk_wish(
        "w1",
        WishOwner::Agent,
        WishStatus::Open,
        Some("m1"),
    )];
    ws.maps
        .insert("m1".into(), mk_map("m1", "w1", NodeStatus::Ready));
    assert_eq!(
        ws.wish_running_protection("w1"),
        None,
        "仅有 Ready 节点且无活跃回合时不应误拦删除"
    );

    ws.generating = true;
    ws.active_turn_wish_id = Some("w1".into());
    assert_eq!(
        ws.wish_running_protection("w1"),
        Some(WishRunningReason::ActiveTurn),
        "幕僚正在处理该愿望回合时必须保护"
    );
    ws.generating = false;
    ws.active_turn_wish_id = None;

    ws.maps.get_mut("m1").expect("m1").nodes[0].status = NodeStatus::Running;
    assert_eq!(
        ws.wish_running_protection("w1"),
        Some(WishRunningReason::ActiveNodes(1)),
        "存在 Running 节点时必须保护"
    );
    ws.maps.get_mut("m1").expect("m1").nodes[0].status = NodeStatus::WaitingHitl;
    assert_eq!(
        ws.wish_running_protection("w1"),
        Some(WishRunningReason::ActiveNodes(1)),
        "存在 WaitingHitl 节点时必须保护"
    );
    ws.maps.get_mut("m1").expect("m1").nodes[0].status = NodeStatus::Done;

    let mut worker = Worker::new("Simon", "claude", "task", 1, "d-1");
    worker.map_ref = Some(MapNodeRef {
        map_id: "m1".into(),
        node_id: "n1".into(),
    });
    ws.session_meta = Some(StaffSessionMeta {
        session_id: "s-1".into(),
        desktop_workspace_id: "ws-1".into(),
        acp_session_id: None,
        memory_summary: String::new(),
        summary_watermark_seq: 0,
        prompt_cursor_seq: 0,
        last_message_seq: 0,
        segment_index: 0,
        round: 0,
        active_proposals: Vec::new(),
        active_workers: vec![worker],
        active_questions: Vec::new(),
        policy_overrides: Vec::new(),
        updated_at_ms: 0,
    });
    assert_eq!(
        ws.wish_running_protection("w1"),
        Some(WishRunningReason::ActiveNodes(1)),
        "存在未结束关联 Worker 时必须保护"
    );
    ws.session_meta.as_mut().expect("meta").active_workers[0].phase =
        WorkerPhase::Failed(WorkerFailure::Restarted);
    assert_eq!(
        ws.wish_running_protection("w1"),
        None,
        "重启失效的旧 Worker 不应永久阻塞删除"
    );
    ws.session_meta.as_mut().expect("meta").active_workers[0].phase =
        WorkerPhase::Finished(WorkerOutcome::Succeeded);
    assert_eq!(
        ws.wish_running_protection("w1"),
        None,
        "Worker 结束后应解除保护"
    );

    ws.pending_dispatch_after_load.push(NodeDispatchConfirm {
        map_id: "m1".into(),
        node_id: "n1".into(),
        node_title: "执行".into(),
        area_id: "area-a".into(),
        agent: "claude".into(),
        model: None,
        prompt: "go".into(),
        reuse_worker_dispatch_id: None,
        autonomous: false,
    });
    assert_eq!(
        ws.wish_running_protection("w1"),
        Some(WishRunningReason::PendingDispatch),
        "存在待派发队列任务时必须保护"
    );
}

/// 场景：验证愿望行菜单按钮在浅色与全部深色主题下的 rest / hover / pressed 状态均互异且前景清晰可见。
/// 数据构造：遍历浅色与深色主题（`ThemeId::ALL`），分别构造未选中与选中状态。
/// 执行过程：调用 `wish_menu_trigger_tokens(derive_staff_theme(theme), focused)`。
/// 预期结果：rest/hover/pressed 背景色两两不同，且按钮前景色与侧栏底色不相等。
#[test]
fn wish_menu_trigger_states_are_distinct_across_light_and_dark_themes() {
    let all_themes = [
        ThemeId::PaperBlue,
        ThemeId::LinenSage,
        ThemeId::SilverViolet,
        ThemeId::InkBlack,
        ThemeId::Graphite,
        ThemeId::WarmObsidian,
        ThemeId::SapphireNight,
        ThemeId::Moonstone,
        ThemeId::DeepPetrol,
    ];
    for id in all_themes {
        let theme = derive_staff_theme(ui::Theme::for_id(id));
        for focused in [false, true] {
            let (rest, hover, active, fg) = wish_menu_trigger_tokens(theme, focused);
            assert_ne!(rest, hover, "主题 {id:?} hover 必须与 rest 不同");
            assert_ne!(hover, active, "主题 {id:?} pressed 必须与 hover 不同");
            assert_ne!(rest, active, "主题 {id:?} pressed 必须与 rest 不同");
            assert_ne!(fg, theme.graphite, "主题 {id:?} 菜单图标在静态下必须可见");
        }
    }
}

/// 用户打开 A 的确认框，迟到的 B 按钮和取消后的 A 回调都不得入队。预先占住
/// 写队列，仅观察命令，不会启动任何任务或真实写入。
#[test]
fn wish_delete_requires_a_matching_live_confirmation() {
    use super::MultisoulApp;
    use gpui::{AppContext, TestAppContext};
    let dir = tempfile::tempdir().expect("隔离测试库");
    let paths = storage::DatabasePaths::isolated_test(dir.path());
    let mut cx = TestAppContext::single();
    let app = cx.new(|cx| {
        MultisoulApp::new_with_pty_factory_and_database_paths(
            cx,
            Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
            paths,
        )
    });
    app.update(&mut cx, |app, cx| {
        app.desktop_workspace.active_id = Some("test".into());
        app.staff.ws.wish_op_running = Some(std::sync::Arc::new(()));
        app.staff.ws.wishes = vec![
            mk_wish("a", WishOwner::Me, WishStatus::Open, None),
            mk_wish("b", WishOwner::Agent, WishStatus::Open, None),
        ];
        app.user_request_delete_wish("a".into(), cx);
        app.user_confirm_delete_wish("b".into(), cx);
        assert!(app.staff.ws.pending_wish_ops.is_empty(), "不能错删 B");
        assert!(app.staff.ws.wish_delete_confirm.is_some(), "保留 A 的确认");
        app.user_cancel_delete_wish(cx);
        app.user_confirm_delete_wish("a".into(), cx);
        assert!(app.staff.ws.pending_wish_ops.is_empty(), "取消后不能删除");
        app.user_request_delete_wish("a".into(), cx);
        app.user_confirm_delete_wish("a".into(), cx);
        app.user_confirm_delete_wish("a".into(), cx);
        assert_eq!(app.staff.ws.pending_wish_ops.len(), 1, "确认只消费一次");
    });
}

/// 已删除的最后一项和残留孤立图都不能自动选中。用户主动恢复时若已切换
/// 到另一个项目，清除冲突的筛选，使恢复的愿望和原图重新可见。
#[test]
fn wish_snapshot_drops_hidden_focus_and_restore_reveals_project() {
    let mut ws = WorkspaceStaffState::default();
    ws.maps
        .insert("m".into(), mk_map("m", "w", NodeStatus::Done));
    ws.maps
        .insert("orphan".into(), mk_map("orphan", "old", NodeStatus::Ready));
    ws.focused_map_id = Some("m".into());
    ws.focused_wish_id = Some("w".into());
    ws.selected_node_id = Some("n1".into());
    let mut wish = mk_wish("w", WishOwner::Agent, WishStatus::Archived, Some("m"));
    assert!(
        ws.apply_wishes_snapshot(vec![wish.clone()], 1),
        "应用删除快照"
    );
    assert!(ws.focused_map().is_none(), "不得自动回显已删图或孤立图");
    ws.focused_map_id = Some("m".into());
    assert!(ws.focused_map().is_none(), "历史记录不能重新激活已删图");
    assert!(ws.selected_node_id.is_none(), "清理失效节点");
    assert_eq!(ws.maps.len(), 2, "图仍可按记录查找");
    assert!(
        ws.is_map_wish_archived("m"),
        "已删除愿望的推进图应被识别为归档态"
    );
    ws.project_pulse_filter = Some("area-b".into());
    wish.status = WishStatus::Open;
    ws.apply_wishes_snapshot(vec![wish.clone()], 2);
    ws.reconcile_after_wish_restored(&wish);
    assert!(
        !ws.is_map_wish_archived("m"),
        "恢复愿望后推进图不再处于归档态"
    );
    assert_eq!(
        ws.visible_active_wish_ids(),
        ["w"],
        "项目筛选不得隐藏已恢复项"
    );
    assert_eq!(
        ws.focused_map().map(|m| m.id.as_str()),
        Some("m"),
        "还原关联"
    );
}

/// 删除请求发出后手动选中 C，A 的迟到成功回调不应再把用户拉回紧邻 A 的 B。
#[test]
fn wish_late_delete_keeps_newer_manual_selection() {
    let mut ws = WorkspaceStaffState::default();
    ws.wishes = ["a", "b", "c"]
        .map(|id| mk_wish(id, WishOwner::Agent, WishStatus::Open, None))
        .into();
    let order = ws.visible_active_wish_ids();
    ws.focused_wish_id = Some("c".into());
    ws.wishes[0].status = WishStatus::Archived;
    ws.reconcile_after_wish_deleted("a", None, &order, true);
    assert_eq!(ws.focused_wish_id.as_deref(), Some("c"), "保留后来的选择");
}

/// 上一轮尚未结束时，排队建图的愿望也受保护。检查不消费请求，不影响其他愿望。
#[test]
fn queued_wish_is_protected_before_map_creation() {
    let mut ws = WorkspaceStaffState::default();
    ws.pending_wake.push_user_request(
        "建图".into(),
        Some(norma::protocol::MessageIntent::ChartMap {
            wish_id: "a".into(),
        }),
        None,
    );
    assert!(
        ws.wish_running_protection("b").is_none(),
        "无关愿望仍可删除"
    );
    assert!(ws.wish_running_protection("a").is_some(), "排队中不得删除");
    assert_eq!(ws.pending_wake.queued_count(), 1, "保留排队的请求");
}
