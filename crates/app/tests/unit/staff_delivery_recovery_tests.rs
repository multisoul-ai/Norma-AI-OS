use super::*;
use crate::app::staff::DeliveryClock;
use brain::knowledge_map::{bind_worker, create_map, WorkspaceAreaCatalog};
use brain::session_store::StaffSessionMeta;
use gpui::TestAppContext;
use norma::protocol::{
    ChartMapPayload, MapNodeCategory, MapNodeInput, NodeActor, NodeStatus, NodeWorkerState,
    TaskMessage, Worker, WorkerFailure, WorkerPhase,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use terminal::{PtyBackend, PtyError};

#[derive(Default)]
struct CountingPty(Arc<AtomicUsize>);

impl PtyBackend for CountingPty {
    fn write(&mut self, _: &[u8]) -> Result<(), PtyError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn resize(&mut self, _: u16, _: u16) -> Result<(), PtyError> {
        Ok(())
    }
    fn kill(&mut self) {}
}

fn seed_workspace_worker_map(app: &mut MultisoulApp, node_id: u64, dispatch_id: &str) {
    let ws_id = "ws-delivery-test";
    app.desktop_workspace.active_id = Some(ws_id.into());
    let catalog = WorkspaceAreaCatalog::from_pairs([("area-1", "Norma-AI-OS")]);
    let (mut map, _) = create_map(
        "map-1",
        "wish-1",
        ChartMapPayload {
            area_id: Some("area-1".into()),
            destination_summary: "完成修复".into(),
            notes: String::new(),
            nodes: vec![
                MapNodeInput {
                    id: "n1".into(),
                    title: "修复设置页日志显示不全".into(),
                    question_or_goal: "修复设置页日志区域高度".into(),
                    category: MapNodeCategory::Execution,
                    actor: NodeActor::Ai,
                    area_id: Some("area-1".into()),
                    blocked_by: vec![],
                },
                MapNodeInput {
                    id: "dest".into(),
                    title: "人工验收".into(),
                    question_or_goal: "核对截图".into(),
                    category: MapNodeCategory::Destination,
                    actor: NodeActor::Hitl,
                    area_id: Some("area-1".into()),
                    blocked_by: vec!["n1".into()],
                },
            ],
        },
        &catalog,
        100,
        None,
    )
    .expect("create map");
    bind_worker(
        &mut map,
        "n1",
        "area-1".into(),
        node_id,
        dispatch_id.into(),
        None,
        110,
    )
    .expect("bind worker");
    app.staff.ws.maps.insert(map.id.clone(), map);
    let mut worker = Worker::new("antigravity", "Antigravity CLI", "修复日志", 1, dispatch_id);
    worker.card_id = Some(node_id);
    worker.area_id = Some("area-1".into());
    worker.phase = WorkerPhase::Typed;
    let meta = StaffSessionMeta {
        session_id: "sess-delivery-test".into(),
        desktop_workspace_id: ws_id.into(),
        acp_session_id: None,
        memory_summary: String::new(),
        summary_watermark_seq: 0,
        prompt_cursor_seq: 0,
        last_message_seq: 0,
        segment_index: 0,
        round: 1,
        active_proposals: Vec::new(),
        active_workers: vec![worker],
        active_questions: Vec::new(),
        policy_overrides: Vec::new(),
        updated_at_ms: 110,
    };
    app.staff.ws.session_meta = Some(meta);
}

fn spawn_test_staff_card(app: &mut MultisoulApp, dispatch_id: &str) -> u64 {
    let node_id = app
        .runtime
        .spawn_agent(
            canvas::AgentProfile::Antigravity,
            canvas::CanvasRect::new(0.0, 0.0, 640.0, 480.0),
            80,
            24,
        )
        .expect("spawn test agent card");
    app.runtime
        .rebind_staff_dispatch(node_id, dispatch_id.to_owned());
    node_id
}

/// 场景：Antigravity CLI 在 `Typed` 粘贴后 34ms（早于 100ms `ENTER_DELAY`）就发回 `UserPromptSubmit`。
/// 数据构造：挂载 CountingPty 的 Antigravity 卡片，投递时钟处于 `WorkerPhase::Typed`，推进图节点 `n1` 已绑定。
/// 执行过程：
///   1. 在 `Typed` 阶段直接调用 `confirm_staff_delivery(node_id, cx)`；
///   2. 用 `Instant::now() + 20s` 驱动 `tick_staff_workers`。
///
/// 预期结果：
///   - 正断言：时钟立即清除、`active_workers` 进入 `Running`、推进图节点保持 `Running(Active)`；
///   - 负断言：PTY 不再收到补打回车（写计数保持 0），推进图不标为 `Failed`。
#[test]
fn typed_stage_user_prompt_submit_confirms_without_false_timeout() {
    let mut test = TestAppContext::single();
    let writes = Arc::new(AtomicUsize::new(0));
    let w = writes.clone();
    let factory: runtime::PtyFactory =
        Box::new(move |_, _, _, _| Ok(Box::new(CountingPty(w.clone()))));
    let (host, cx) = test.add_window_view(|_, cx| MultisoulApp::new_with_pty_factory(cx, factory));
    let dispatch_id = "disp-fast-34ms";
    let now = Instant::now();
    host.update(cx, |app, cx| {
        let node_id = spawn_test_staff_card(app, dispatch_id);
        seed_workspace_worker_map(app, node_id, dispatch_id);
        app.staff.clocks.insert(
            node_id,
            DeliveryClock {
                dispatch: dispatch_id.into(),
                prompt: "修复日志".into(),
                since: now,
                grace_spent: false,
                saw_ready_before_type: true,
                phase: WorkerPhase::Typed,
            },
        );
        app.confirm_staff_delivery(node_id, cx);
        app.tick_staff_workers(now + Duration::from_secs(20), cx);

        assert!(
            !app.staff.clocks.contains_key(&node_id),
            "Typed 阶段收到 UserPromptSubmit 后必须立即移除投递计时器"
        );
        assert_eq!(
            writes.load(Ordering::Relaxed),
            0,
            "确认后不得再向正在运行的卡片补发多余回车"
        );
        let worker = &app
            .staff
            .ws
            .session_meta
            .as_ref()
            .expect("meta")
            .active_workers[0];
        assert_eq!(
            worker.phase,
            WorkerPhase::Running,
            "确认后 active_workers 必须进入 Running"
        );
        let n1 = app.staff.ws.maps["map-1"]
            .nodes
            .iter()
            .find(|n| n.id == "n1")
            .expect("n1");
        assert_eq!(n1.status, NodeStatus::Running, "推进图节点必须保持 Running");
        assert_ne!(
            n1.status,
            NodeStatus::Failed,
            "已确认运行的节点绝不可在 15s 后误标 Failed"
        );
    });
}

/// 场景：真实 15s 投递超时后，卡片才进入运行，随后正常完成（`Outcome::Succeeded`）。
/// 数据构造：处于 `Submitted { retried: true }` 且尚未收到运行钩子的卡片与已绑定推进图节点 `n1`。
/// 执行过程：
///   1. 在 `now + 16s` 触发 `tick_staff_workers`（进入 `Unconfirmed`）；
///   2. 调用 `sync_staff_runtime_task_state(node_id, &AgentTaskState::Thinking, cx)` 模拟晚到运行钩子；
///   3. 调用 `sync_workspace_worker_outcome(dispatch_id, Outcome::Succeeded, "done", cx)` 模拟最终完成。
///
/// 预期结果：
///   - 正断言：步骤 1 写 `Failed(Unconfirmed)` 与 `WorkerNeedsAttention`（非 `Finished`）；步骤 2 恢复 `Running(Active)`；步骤 3 进入 `FinishedPendingReview`；
///   - 负断言：步骤 1 不写入 `WorkerFinished(Failed)`，步骤 3 不会被终态幂等守卫吞掉。
#[test]
fn unconfirmed_timeout_recovers_on_late_signal_and_never_drops_real_completion() {
    let mut test = TestAppContext::single();
    let factory: runtime::PtyFactory = Box::new(|_, _, _, _| Ok(Box::new(CountingPty::default())));
    let (host, cx) = test.add_window_view(|_, cx| MultisoulApp::new_with_pty_factory(cx, factory));
    let dispatch_id = "disp-late-recover";
    let now = Instant::now();
    host.update(cx, |app, cx| {
        let node_id = spawn_test_staff_card(app, dispatch_id);
        seed_workspace_worker_map(app, node_id, dispatch_id);
        app.staff.clocks.insert(
            node_id,
            DeliveryClock {
                dispatch: dispatch_id.into(),
                prompt: "修复图片误报".into(),
                since: now,
                grace_spent: false,
                saw_ready_before_type: true,
                phase: WorkerPhase::Submitted { retried: true },
            },
        );

        app.tick_staff_workers(now + Duration::from_secs(16), cx);
        let worker = &app.staff.ws.session_meta.as_ref().expect("meta").active_workers[0];
        assert_eq!(
            worker.phase,
            WorkerPhase::Failed(WorkerFailure::Unconfirmed),
            "15s 超时只应标为 Failed(Unconfirmed)，不得伪造成 Finished"
        );
        assert!(
            app.staff.unconfirmed_nodes.contains(&node_id),
            "超时卡片必须登记在 unconfirmed_nodes 供后续 O(1) 恢复"
        );
        assert!(
            app.staff
                .ws
                .messages
                .iter()
                .any(|r| matches!(&r.message, TaskMessage::WorkerNeedsAttention { dispatch_id: d, .. } if d == dispatch_id)),
            "15s 超时应记录 WorkerNeedsAttention 提醒而非虚假结束"
        );
        assert!(
            !app.staff
                .ws
                .messages
                .iter()
                .any(|r| matches!(&r.message, TaskMessage::WorkerFinished { .. })),
            "15s 超时不得写入 WorkerFinished 导致误判卡片已退出"
        );

        app.sync_staff_runtime_task_state(node_id, &runtime::AgentTaskState::Thinking, cx);
        let worker = &app.staff.ws.session_meta.as_ref().expect("meta").active_workers[0];
        assert_eq!(
            worker.phase,
            WorkerPhase::Running,
            "晚到 Thinking 必须把 active_workers 从 Unconfirmed 恢复为 Running"
        );
        let n1 = app.staff.ws.maps["map-1"]
            .nodes
            .iter()
            .find(|n| n.id == "n1")
            .expect("n1");
        assert_eq!(
            n1.status,
            NodeStatus::Running,
            "晚到 Thinking 必须自动恢复推进图节点为 Running"
        );
        assert_eq!(n1.failure_reason, None, "恢复后必须清除超时 failure_reason");

        app.sync_workspace_worker_outcome(dispatch_id, Outcome::Succeeded, "已修复", cx);
        let n1 = app.staff.ws.maps["map-1"]
            .nodes
            .iter()
            .find(|n| n.id == "n1")
            .expect("n1");
        assert_eq!(
            n1.worker_state,
            Some(NodeWorkerState::FinishedPendingReview),
            "卡片真实完成后必须进入 FinishedPendingReview，不得被先前的超时锁死"
        );
    });
}
