//! Worker 状态机：每次输入只走一条转换，效果由宿主执行。
use brain::staff::worker_life::{step, Effect, Input, CONFIRM_WINDOW, ENTER_DELAY, ENTER_RETRY};
use brain::staff::TaskStore;
use norma::protocol::{Task, Worker, WorkerFailure, WorkerOutcome, WorkerPhase};
use std::time::Duration;

fn tick(elapsed: Duration, accepts_input: bool) -> Input {
    Input::Tick {
        elapsed,
        accepts_input,
    }
}

/// 场景：一张新卡从预留走到确认，中间含一次补回车和超时。
/// 数据构造：阶段从 Reserved 开始；回车延迟 100 毫秒，补回车 5 秒，确认窗口 15 秒。
/// 执行过程：Spawned → OutputQuiet → 99ms → 100ms → 4s → 5s → 14s → 15s。
/// 预期结果：只有该打字、该回车、该补回车时有效果；15 秒变成未确认，不再补第二次。
#[test]
fn delivery_types_enters_once_more_then_times_out() {
    assert_eq!(
        ENTER_DELAY,
        Duration::from_millis(100),
        "回车延迟是 100 毫秒"
    );
    assert_eq!(ENTER_RETRY, Duration::from_secs(5), "只在 5 秒补一次回车");
    assert_eq!(
        CONFIRM_WINDOW,
        Duration::from_secs(15),
        "15 秒还没确认就是没送达"
    );
    let (phase, effects) = step(WorkerPhase::Reserved, Input::Spawned);
    assert_eq!(phase, WorkerPhase::Spawning, "进程起来后等它能接收输入");
    assert!(effects.is_empty(), "拉起进程是宿主在 Spawned 之前做的");
    let (phase, effects) = step(phase, Input::OutputQuiet);
    assert_eq!(phase, WorkerPhase::Typed, "可以打字了");
    assert_eq!(effects, vec![Effect::Type], "效果是把 prompt 打进去");
    let (phase, effects) = step(phase, tick(Duration::from_millis(99), true));
    assert_eq!(phase, WorkerPhase::Typed, "99 毫秒还不到回车");
    assert!(effects.is_empty(), "没到点就没有效果");
    let (phase, effects) = step(phase, tick(ENTER_DELAY, true));
    assert_eq!(phase, WorkerPhase::Submitted { retried: false }, "到点提交");
    assert_eq!(effects, vec![Effect::PressEnter], "按一次回车");
    let (waiting, effects) = step(phase, tick(Duration::from_secs(4), true));
    assert_eq!(waiting, phase, "4 秒不补回车");
    assert!(effects.is_empty(), "4 秒没有效果");
    let (phase, effects) = step(phase, tick(ENTER_RETRY, false));
    assert_eq!(
        phase,
        WorkerPhase::Submitted { retried: false },
        "卡片不收输入时不补回车"
    );
    assert!(effects.is_empty(), "拒收输入就继续等");
    let (phase, effects) = step(phase, tick(ENTER_RETRY, true));
    assert_eq!(
        phase,
        WorkerPhase::Submitted { retried: true },
        "5 秒补一次回车"
    );
    assert_eq!(effects, vec![Effect::PressEnter], "第二次也是回车");
    let (phase, effects) = step(phase, tick(Duration::from_secs(14), true));
    assert_eq!(
        phase,
        WorkerPhase::Submitted { retried: true },
        "补过之后 14 秒仍在等确认"
    );
    assert!(effects.is_empty(), "不再补第三次");
    let (phase, effects) = step(phase, tick(CONFIRM_WINDOW, false));
    assert_eq!(
        phase,
        WorkerPhase::Failed(WorkerFailure::Unconfirmed),
        "15 秒没确认就是没送达"
    );
    assert!(effects.is_empty(), "超时只改阶段，不叫醒幕僚");
}

/// 场景：确认和撤回谁先到。
/// 数据构造：已经提交、尚未 Running 的 Worker。
/// 执行过程：先确认再撤回；另一条先撤回。
/// 预期结果：确认之后的撤回被忽略并留在 Running；撤回本身是中断，新开的卡要关，复用的卡不关。
#[test]
fn withdraw_after_prompt_submit_is_ignored() {
    let (running, effects) = step(
        WorkerPhase::Submitted { retried: false },
        Input::PromptSubmitHook,
    );
    assert_eq!(running, WorkerPhase::Running, "确认之后才算在跑");
    assert!(effects.is_empty(), "确认不产生额外效果");
    let (still, effects) = step(running, Input::Withdraw { close_card: true });
    assert_eq!(still, WorkerPhase::Running, "已经在跑就撤不回");
    assert!(effects.is_empty(), "晚到的撤回没有效果");
    let (stopped, effects) = step(WorkerPhase::Typed, Input::Withdraw { close_card: true });
    assert_eq!(
        stopped,
        WorkerPhase::Finished(WorkerOutcome::Interrupted),
        "还没确认时撤回结束这一轮"
    );
    assert_eq!(
        effects,
        vec![Effect::Interrupt, Effect::CloseCard],
        "新开的卡要中断并关闭"
    );
    let (_, effects) = step(WorkerPhase::Spawning, Input::Withdraw { close_card: false });
    assert_eq!(effects, vec![Effect::Interrupt], "复用的卡只中断，不关闭");
}

/// 场景：超时之后确认才到、打字后回车前即收到确认（如 Antigravity CLI / 非 bracketed paste），以及用户要求再投一次。
/// 数据构造：阶段分别为 Failed(Unconfirmed)、Typed、Spawning。
/// 执行过程：对各阶段喂入 PromptSubmitHook，并对 Unconfirmed 走 Redeliver。
/// 预期结果：
///   - 正断言：Unconfirmed 与 Typed 收到 PromptSubmitHook 都进入 Running；Redeliver 回到 Spawning；
///   - 负断言：尚未打字的 Spawning 收到 PromptSubmitHook 不得误判为 Running。
#[test]
fn late_confirmation_and_redelivery_leave_the_timeout() {
    let (running, _) = step(
        WorkerPhase::Failed(WorkerFailure::Unconfirmed),
        Input::PromptSubmitHook,
    );
    assert_eq!(running, WorkerPhase::Running, "晚到的确认收回未送达");
    let (again, effects) = step(
        WorkerPhase::Failed(WorkerFailure::Unconfirmed),
        Input::Redeliver,
    );
    assert_eq!(again, WorkerPhase::Spawning, "再投一次重新等打字");
    assert!(effects.is_empty(), "再投一次先改阶段，打字等下一次静默");
    let (from_typed, effects) = step(WorkerPhase::Typed, Input::PromptSubmitHook);
    assert_eq!(
        from_typed,
        WorkerPhase::Running,
        "已写入终端的 Typed 阶段若立即收到 UserPromptSubmit（如 Antigravity CLI 在 100ms 回车延迟前已提交）必须立即确认运行"
    );
    assert!(effects.is_empty(), "Typed 直接确认后不得再补发多余回车");
    let (spawning, _) = step(WorkerPhase::Spawning, Input::PromptSubmitHook);
    assert_eq!(
        spawning,
        WorkerPhase::Spawning,
        "尚未写入 prompt 的 Spawning 阶段不得把旧钩子误算作确认"
    );
}

/// 场景：投递超时误标 `staff.worker_needs_attention` 后收到晚到运行确认或直接完成，应自动恢复推进图节点；
/// 真实执行失败（非 `staff.worker_needs_attention`）不得被误恢复。
/// 数据构造：2 节点推进图（AI 执行节点 `n1` + 终点 `dest`）。
/// 执行过程：
///   1. 将 `n1` 标为 `Failed("staff.worker_needs_attention")`，调用 `recover_unconfirmed_worker`；
///   2. 再次标为 `Failed("staff.worker_needs_attention")`，直接调用 `mark_worker_finished_pending_review`；
///   3. 将 `n1` 标为真实失败 `Failed("staff.worker_failed")`，调用 `recover_unconfirmed_worker`。
///
/// 预期结果：
///   - 正断言：步骤 1 恢复为 `Running(Active)` 且清空 `failure_reason`；步骤 2 进入 `Running(FinishedPendingReview)` 且清空 `failure_reason`；
///   - 负断言：步骤 3 返回 `None`，真实失败状态保持 `Failed` 不被覆盖。
#[test]
fn recover_unconfirmed_worker_only_clears_delivery_timeout_failures() {
    use brain::knowledge_map::{
        create_map, mark_worker_failed, mark_worker_finished_pending_review,
        recover_unconfirmed_worker, WorkspaceAreaCatalog,
    };
    use norma::protocol::{
        ChartMapPayload, MapNodeCategory, MapNodeInput, NodeActor, NodeStatus, NodeWorkerState,
    };

    let catalog = WorkspaceAreaCatalog::from_pairs([("a1", "Norma-AI-OS")]);
    let (mut map, _) = create_map(
        "m-rec",
        "w-rec",
        ChartMapPayload {
            area_id: Some("a1".into()),
            destination_summary: "完成修复".into(),
            notes: String::new(),
            nodes: vec![
                MapNodeInput {
                    id: "n1".into(),
                    title: "修复日志".into(),
                    question_or_goal: "修复设置页日志显示不全".into(),
                    category: MapNodeCategory::Execution,
                    actor: NodeActor::Ai,
                    area_id: Some("a1".into()),
                    blocked_by: vec![],
                },
                MapNodeInput {
                    id: "dest".into(),
                    title: "人工验收".into(),
                    question_or_goal: "确认恢复正常".into(),
                    category: MapNodeCategory::Destination,
                    actor: NodeActor::Hitl,
                    area_id: Some("a1".into()),
                    blocked_by: vec!["n1".into()],
                },
            ],
        },
        &catalog,
        100,
        None,
    )
    .expect("create map");

    mark_worker_failed(&mut map, "n1", "staff.worker_needs_attention".into(), 200)
        .expect("mark unconfirmed");
    let rec = recover_unconfirmed_worker(&mut map, "n1", 300);
    assert!(rec.is_some(), "投递超时的误报节点应能自动恢复为运行中");
    let n1 = map.nodes.iter().find(|n| n.id == "n1").expect("n1");
    assert_eq!(n1.status, NodeStatus::Running, "恢复后状态应回到 Running");
    assert_eq!(
        n1.worker_state,
        Some(NodeWorkerState::Active),
        "恢复后 worker_state 应回到 Active"
    );
    assert_eq!(n1.failure_reason, None, "恢复后必须清空误报 failure_reason");

    mark_worker_failed(&mut map, "n1", "staff.worker_needs_attention".into(), 400)
        .expect("mark unconfirmed again");
    mark_worker_finished_pending_review(&mut map, "n1", 500)
        .expect("finish directly from unconfirmed");
    let n1 = map.nodes.iter().find(|n| n.id == "n1").expect("n1");
    assert_eq!(n1.status, NodeStatus::Running, "完成后进入待验收运行态");
    assert_eq!(
        n1.worker_state,
        Some(NodeWorkerState::FinishedPendingReview),
        "直接完成时应进入 FinishedPendingReview"
    );
    assert_eq!(n1.failure_reason, None, "完成后必须清空旧的 failure_reason");

    mark_worker_failed(&mut map, "n1", "staff.worker_failed".into(), 600).expect("mark real fail");
    let blocked = recover_unconfirmed_worker(&mut map, "n1", 700);
    assert!(blocked.is_none(), "真实执行失败不得被晚到确认恢复覆盖");
    let n1 = map.nodes.iter().find(|n| n.id == "n1").expect("n1");
    assert_eq!(n1.status, NodeStatus::Failed, "真实失败节点必须保持 Failed");
}

/// 场景：进程重启时任务里还有没结束的 Worker。
/// 数据构造：自动派发次数是 3；一个 Worker 在 Running，一个已经成功结束。
/// 执行过程：写入快照后用新 Store 加载，再加载一次。
/// 预期结果：Running 变成 Failed(Restarted)，成功的不变；次数仍是 3；只排队一次唤醒。
#[test]
fn restart_fails_unfinished_workers_without_counting_a_dispatch() {
    let dir = tempfile::tempdir().expect("root");
    let store = TaskStore::new(dir.path().into());
    let mut task = Task::new("a", "ws", "project", "Ship");
    task.auto_dispatches = 3;
    let mut running = Worker::new("Alan", "Codex", "Build", 7, "d-run");
    running.phase = WorkerPhase::Running;
    let mut done = Worker::new("Bella", "Claude", "Review", 8, "d-done");
    done.phase = WorkerPhase::Finished(WorkerOutcome::Succeeded);
    task.workers.push(running);
    task.workers.push(done);
    store.create(task).expect("create");
    let loaded = TaskStore::new(dir.path().into());
    let task = loaded.get("ws", "a").expect("reload");
    assert_eq!(
        task.workers[0].phase,
        WorkerPhase::Failed(WorkerFailure::Restarted),
        "没结束的 Worker 在加载时失败"
    );
    assert_eq!(
        task.workers[1].phase,
        WorkerPhase::Finished(WorkerOutcome::Succeeded),
        "已经成功的不改"
    );
    assert_eq!(task.auto_dispatches, 3, "重启唤醒不计入自动派发次数");
    assert_eq!(
        loaded.take_restart_wakes(),
        vec![("ws".into(), "a".into())],
        "每个任务只唤醒一次"
    );
    assert!(loaded.take_restart_wakes().is_empty(), "唤醒队列取走后就空");
    let again = TaskStore::new(dir.path().into());
    assert_eq!(
        again.get("ws", "a").expect("second").workers[0].phase,
        WorkerPhase::Failed(WorkerFailure::Restarted),
        "再次加载不再改已经失败的 Worker"
    );
    assert!(
        again.take_restart_wakes().is_empty(),
        "已经是重启失败的任务不再唤醒"
    );
}

/// 场景：进程退出和主动停止。
/// 数据构造：Running 遇到 Exited 和 Stop；已经结束的再遇到 Restarted。
/// 预期结果：退出是失败并唤醒；停止是中断且不唤醒；终态被重启输入忽略。
#[test]
fn exit_wakes_and_stop_does_not_and_terminal_phases_stay() {
    let (phase, effects) = step(WorkerPhase::Running, Input::Exited);
    assert_eq!(
        phase,
        WorkerPhase::Finished(WorkerOutcome::Failed),
        "进程退出记为失败"
    );
    assert_eq!(effects, vec![Effect::WakeStaff], "退出要告诉幕僚");
    let (phase, effects) = step(WorkerPhase::Waiting, Input::Stop);
    assert_eq!(
        phase,
        WorkerPhase::Finished(WorkerOutcome::Interrupted),
        "停止记为中断"
    );
    assert!(effects.is_empty(), "停止不额外唤醒");
    let (phase, effects) = step(
        WorkerPhase::Finished(WorkerOutcome::Succeeded),
        Input::Restarted,
    );
    assert_eq!(
        phase,
        WorkerPhase::Finished(WorkerOutcome::Succeeded),
        "成功结果不被重启改写"
    );
    assert!(effects.is_empty(), "终态没有唤醒");
}
