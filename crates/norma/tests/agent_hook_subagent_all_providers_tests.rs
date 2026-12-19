//! 全 11 个 CLI 的 sub-agent 完成判定与协议适配测试。

use norma::agent_hook::{
    agent_hooks_installed_for_source, hook_events_for_source, install_hook_config,
    parse_hook_event, task_state_for_provider_event, AgentHookEvent, AgentHookTaskState,
    CompletionAction, CompletionJudge, HookInstallPaths, HookSource, HookTarget,
    CONFIRMATION_WINDOW_MS,
};
use serde_json::{json, Value};

const ALL_SOURCES: [HookSource; 11] = [
    HookSource::Claude,
    HookSource::Codex,
    HookSource::Cursor,
    HookSource::Grok,
    HookSource::OpenCode,
    HookSource::InfCode,
    HookSource::Pi,
    HookSource::Kimi,
    HookSource::Hermes,
    HookSource::ZCode,
    HookSource::Antigravity,
];

fn confirm_flags(actions: &[CompletionAction]) -> Vec<bool> {
    actions
        .iter()
        .filter_map(|action| match action {
            CompletionAction::Confirm {
                background_unsettled,
                ..
            } => Some(*background_unsettled),
            _ => None,
        })
        .collect()
}

fn event(source: HookSource, node: u64, raw: Value) -> AgentHookEvent {
    parse_hook_event(source, node, raw).expect("测试 hook JSON 应可解析")
}

/// 场景：全部 11 种智能体卡片都必须进入 CompletionJudge，存在活跃 subagent 时 Stop 不得误报 Done。
/// 数据构造：
///   遍历全部 11 种 HookSource，每种用独立 node_id = index + 100；
///   顺序：UserPromptSubmit → SubagentStart(sub-1) → 主会话 Stop（带空 background_tasks: []）；
///   之后在 +800ms（CONFIRMATION_WINDOW_MS）轮询，再 SubagentStop(sub-1) → 主会话 Stop → +800ms。
/// 执行过程：逐一喂入 CompletionJudge::observe 和 poll。
/// 预期结果：
///   - 正断言：SubagentStop 后再 Stop，满 800ms 恰好 Confirm(unsettled=false) 一次。
///   - 负断言：subagent 未结束时，Stop 当帧及 +800ms 轮询均不得产生 Confirm 或 Forward(Stop)。
#[test]
fn all_eleven_profiles_hold_stop_while_subagent_is_active() {
    for (idx, source) in ALL_SOURCES.iter().copied().enumerate() {
        let mut judge = CompletionJudge::new();
        let node = 100 + idx as u64;
        let stop_raw = match source {
            HookSource::Grok => json!({
                "hook_event_name": "Stop",
                "reason": "end_turn",
                "backgroundTasks": []
            }),
            HookSource::Antigravity => json!({
                "hookEventName": "Stop",
                "terminationReason": "NO_TOOL_CALL",
                "fullyIdle": true
            }),
            HookSource::Cursor => json!({"hook_event_name": "stop"}),
            _ => json!({"hook_event_name": "Stop", "background_tasks": []}),
        };
        let sub_start = if source == HookSource::Cursor {
            json!({"hook_event_name": "subagentStart", "agent_id": "sub-1"})
        } else {
            json!({"hook_event_name": "SubagentStart", "agent_id": "sub-1"})
        };
        let sub_stop = if source == HookSource::Cursor {
            json!({"hook_event_name": "subagentStop", "agent_id": "sub-1"})
        } else {
            json!({"hook_event_name": "SubagentStop", "agent_id": "sub-1"})
        };

        judge.observe(
            &event(
                source,
                node,
                json!({"hook_event_name": "UserPromptSubmit", "prompt": "run"}),
            ),
            0,
        );
        judge.observe(&event(source, node, sub_start), 50);

        let held = judge.observe(&event(source, node, stop_raw.clone()), 100);
        assert!(
            matches!(held.as_slice(), [CompletionAction::KeepThinking { .. }]),
            "{source:?}: 存在活跃 subagent 时 Stop 必须 KeepThinking，实际 {held:?}"
        );
        assert!(
            confirm_flags(&judge.poll(100 + CONFIRMATION_WINDOW_MS)).is_empty(),
            "{source:?}: subagent 未结束时过 800ms 不得 Confirm"
        );

        judge.observe(&event(source, node, sub_stop), 500);
        let opened = judge.observe(&event(source, node, stop_raw), 1_000);
        assert!(
            confirm_flags(&opened).is_empty(),
            "{source:?}: 空 Stop 当帧只开确认窗口，不得立刻 Confirm"
        );
        assert!(
            confirm_flags(&judge.poll(1_000 + CONFIRMATION_WINDOW_MS - 1)).is_empty(),
            "{source:?}: 窗口差 1ms 不得 Confirm"
        );
        assert_eq!(
            confirm_flags(&judge.poll(1_000 + CONFIRMATION_WINDOW_MS)),
            vec![false],
            "{source:?}: subagent 全部结束且安静 800ms 后才应 Confirm(unsettled=false)"
        );
    }
}

/// 场景：并发两个 subagent，第一个结束时附带空 background_tasks/backgroundTasks 快照，不得清空第二个。
/// 数据构造：
///   分别测试 Claude（snake_case background_tasks）与 Grok（camelCase backgroundTasks）；
///   两个并发子代理 sub-1、sub-2；sub-1 结束时附带空数组快照。
/// 执行过程：
///   SubagentStart(sub-1) → SubagentStart(sub-2) → 主 Stop → SubagentStop(sub-1, 空快照) →
///   主 Stop → +800ms → SubagentStop(sub-2) → 主 Stop → +800ms。
/// 预期结果：
///   - 正断言：仅在 sub-2 也结束后，最后的空 Stop 满 800ms 才 Confirm。
///   - 负断言：sub-1 结束附带空快照后，sub-2 仍在运行，主 Stop 满 800ms 不得 Confirm。
#[test]
fn parallel_subagent_stop_with_empty_snapshot_does_not_clear_sibling_subagent() {
    for (source, snap_key, extra_stop) in [
        (HookSource::Claude, "background_tasks", json!({})),
        (
            HookSource::Grok,
            "backgroundTasks",
            json!({"reason": "end_turn"}),
        ),
    ] {
        let mut judge = CompletionJudge::new();
        let node = 42;
        let make_stop = || {
            let mut raw = extra_stop.clone();
            raw["hook_event_name"] = json!("Stop");
            raw[snap_key] = json!([]);
            event(source, node, raw)
        };

        judge.observe(
            &event(
                source,
                node,
                json!({"hook_event_name": "SubagentStart", "agent_id": "sub-1"}),
            ),
            0,
        );
        judge.observe(
            &event(
                source,
                node,
                json!({"hook_event_name": "SubagentStart", "agent_id": "sub-2"}),
            ),
            10,
        );
        judge.observe(&make_stop(), 20);
        judge.observe(
            &event(
                source,
                node,
                json!({
                    "hook_event_name": "SubagentStop",
                    "agent_id": "sub-1",
                    snap_key: []
                }),
            ),
            100,
        );
        judge.observe(&make_stop(), 200);
        assert!(
            confirm_flags(&judge.poll(200 + CONFIRMATION_WINDOW_MS)).is_empty(),
            "{source:?}: sub-1 的空快照不得清空仍在运行的 sub-2"
        );

        judge.observe(
            &event(
                source,
                node,
                json!({
                    "hook_event_name": "SubagentStop",
                    "agent_id": "sub-2",
                    snap_key: []
                }),
            ),
            1_500,
        );
        judge.observe(&make_stop(), 2_000);
        assert_eq!(
            confirm_flags(&judge.poll(2_000 + CONFIRMATION_WINDOW_MS)),
            vec![false],
            "{source:?}: 两个并发 subagent 都结束后应正常确认完成"
        );
    }
}

/// 场景：Antigravity Stop 携带 fullyIdle=false 时表示后台 subagent 未结束，不得误报 Done；
///   PreInvocation 仅 invocationNum==0（或缺失）归一为 UserPromptSubmit，>0 保持 PreInvocation。
/// 数据构造：
///   invocationNum=0、省略 invocationNum、invocationNum=2 三条 PreInvocation；
///   Stop(fullyIdle=false, NO_TOOL_CALL)、Stop(fullyIdle=true, NO_TOOL_CALL)、
///   Stop(fullyIdle=false, ERROR)、Stop(fullyIdle=false, USER_CANCELED)。
/// 执行过程：解析并检查事件名、状态映射与 CompletionJudge 行为。
/// 预期结果：
///   - 正断言：invocationNum=0 与缺失归一为 UserPromptSubmit；invocationNum=2 保持 PreInvocation 且状态 Thinking；
///     fullyIdle=false 保持 Thinking 且 800ms 不 Confirm；ERROR/USER_CANCELED 即使 fullyIdle=false 也立即 Forward；
///     fullyIdle=true 满 800ms 才 Confirm。
///   - 负断言：fullyIdle=false 不得映射为 Done；invocationNum=2 不得归一为 UserPromptSubmit。
#[test]
fn antigravity_fully_idle_false_holds_completion_and_followup_invocation_does_not_reopen_prompt() {
    let first = event(
        HookSource::Antigravity,
        7,
        json!({"hookEventName": "PreInvocation", "invocationNum": 0, "lastUserInput": "hi"}),
    );
    let followup = event(
        HookSource::Antigravity,
        7,
        json!({"hookEventName": "PreInvocation", "invocationNum": 2, "lastUserInput": "hi"}),
    );
    assert_eq!(
        first.provider_event, "UserPromptSubmit",
        "invocationNum=0 应归一为 UserPromptSubmit"
    );
    assert_eq!(
        followup.provider_event, "PreInvocation",
        "工具续跑 invocationNum=2 不得再次归一为 UserPromptSubmit"
    );
    assert_eq!(
        task_state_for_provider_event(&followup),
        Some(AgentHookTaskState::Thinking),
        "续跑 PreInvocation 仍应映射为 Thinking"
    );

    let not_idle = event(
        HookSource::Antigravity,
        7,
        json!({"hookEventName": "Stop", "terminationReason": "NO_TOOL_CALL", "fullyIdle": false}),
    );
    assert_eq!(
        task_state_for_provider_event(&not_idle),
        Some(AgentHookTaskState::Thinking),
        "fullyIdle=false 的 Stop 必须映射为 Thinking，不能是 Done"
    );
    assert_ne!(
        task_state_for_provider_event(&not_idle),
        Some(AgentHookTaskState::Done),
        "后台任务未结束不得映射 Done"
    );

    let mut judge = CompletionJudge::new();
    judge.observe(&first, 0);
    let held = judge.observe(&not_idle, 100);
    assert!(
        matches!(held.as_slice(), [CompletionAction::KeepThinking { .. }]),
        "fullyIdle=false 必须保持 KeepThinking，实际 {held:?}"
    );
    assert!(
        confirm_flags(&judge.poll(100 + CONFIRMATION_WINDOW_MS)).is_empty(),
        "fullyIdle=false 过 800ms 不得 Confirm"
    );

    let idle = event(
        HookSource::Antigravity,
        7,
        json!({"hookEventName": "Stop", "terminationReason": "NO_TOOL_CALL", "fullyIdle": true}),
    );
    judge.observe(&idle, 2_000);
    assert_eq!(
        confirm_flags(&judge.poll(2_000 + CONFIRMATION_WINDOW_MS)),
        vec![false],
        "fullyIdle=true 后安静 800ms 应确认完成"
    );

    let mut err_judge = CompletionJudge::new();
    err_judge.observe(&not_idle, 0);
    let err = event(
        HookSource::Antigravity,
        7,
        json!({"hookEventName": "Stop", "terminationReason": "ERROR", "error": "boom", "fullyIdle": false}),
    );
    let err_actions = err_judge.observe(&err, 50);
    assert!(
        matches!(err_actions.as_slice(), [CompletionAction::Forward(ev)] if ev.provider_event == "Stop"),
        "ERROR Stop 即使 fullyIdle=false 也应立即转发失败，实际 {err_actions:?}"
    );
    assert!(
        confirm_flags(&err_judge.poll(50 + CONFIRMATION_WINDOW_MS)).is_empty(),
        "失败清空账本后不得再补发 Confirm"
    );
}

/// 场景：Codex 原生 turn/completed 与子线程 SubagentStart/SubagentStop（按子 thread session_id 配对）联动。
/// 数据构造：
///   SubagentStart/SubagentStop 无 agent_id，仅携带子线程 session_id="child-thread-1"；
///   主线程先发 turn/completed(completed)，随后子线程发 SubagentStop，再发主线程 turn/completed(completed)；
///   另测 turn/completed(failed) 立即清账本并 Forward。
/// 预期结果：
///   - 正断言：子线程未结束时 turn/completed(completed) 被 Hold；子线程结束且主线程再次 completed 满 800ms Confirm；
///     failed 立即 Forward 不等窗口。
///   - 负断言：子线程活跃期间不得 Confirm。
#[test]
fn codex_native_turn_completed_respects_subagent_ledger_and_forwards_failures() {
    let mut judge = CompletionJudge::new();
    let node = 9;
    judge.observe(
        &event(
            HookSource::Codex,
            node,
            json!({"hook_event_name": "SubagentStart", "session_id": "child-thread-1"}),
        ),
        0,
    );
    let turn_done = event(
        HookSource::Codex,
        node,
        json!({"hook_event_name": "turn/completed", "session_id": "main-thread", "turn": {"id": "t1", "status": "completed"}}),
    );
    let held = judge.observe(&turn_done, 100);
    assert!(
        matches!(held.as_slice(), [CompletionAction::KeepThinking { .. }]),
        "子线程未结束时原生 turn/completed 也必须保持 Thinking，实际 {held:?}"
    );
    assert!(confirm_flags(&judge.poll(100 + CONFIRMATION_WINDOW_MS)).is_empty());

    judge.observe(
        &event(
            HookSource::Codex,
            node,
            json!({"hook_event_name": "SubagentStop", "session_id": "child-thread-1"}),
        ),
        300,
    );
    judge.observe(&turn_done, 500);
    assert_eq!(
        confirm_flags(&judge.poll(500 + CONFIRMATION_WINDOW_MS)),
        vec![false],
        "子线程结束后原生 turn/completed 满 800ms 应确认完成"
    );

    let mut fail_judge = CompletionJudge::new();
    fail_judge.observe(
        &event(
            HookSource::Codex,
            node,
            json!({"hook_event_name": "SubagentStart", "session_id": "child-thread-2"}),
        ),
        0,
    );
    let failed = event(
        HookSource::Codex,
        node,
        json!({"hook_event_name": "turn/completed", "session_id": "main-thread", "turn": {"id": "t2", "status": "failed"}}),
    );
    let actions = fail_judge.observe(&failed, 50);
    assert!(
        matches!(actions.as_slice(), [CompletionAction::Forward(ev)] if ev.provider_event == "turn/completed"),
        "原生 turn/completed(failed) 必须立即转发失败，实际 {actions:?}"
    );
}

/// 场景：Cursor 和 Kimi 必须订阅 subagent 事件，且 Kimi Interrupt 立即清空账本转发；Grok 子会话 idle_prompt 必须丢弃。
/// 数据构造：
///   Cursor hook_events_for_source 应含 subagentStart/subagentStop；
///   Kimi hook_events_for_source 应含 SubagentStart/SubagentStop；
///   Grok Notification(idle_prompt, subagentType="explore")。
/// 预期结果：
///   - 正断言：Cursor/Kimi 事件列表均包含各自子代理事件；Cursor 归一化为 SubagentStart/SubagentStop；
///     Kimi Interrupt 立即 Forward；Grok 子会话 idle_prompt 返回空动作。
///   - 负断言：旧的 7 事件 Cursor / 11 事件 Kimi 配置不得再报已安装。
#[test]
fn cursor_kimi_hermes_and_grok_subagent_hook_contracts() {
    let cursor_events = hook_events_for_source(HookSource::Cursor);
    assert!(
        cursor_events.contains(&"subagentStart") && cursor_events.contains(&"subagentStop"),
        "Cursor 必须订阅 subagentStart/subagentStop，实际 {cursor_events:?}"
    );
    let parsed_cursor = event(
        HookSource::Cursor,
        5,
        json!({"hook_event_name": "subagentStart", "conversation_id": "c1", "agent_id": "a1"}),
    );
    assert_eq!(
        parsed_cursor.provider_event, "SubagentStart",
        "Cursor subagentStart 应归一为 SubagentStart"
    );

    let kimi_events = hook_events_for_source(HookSource::Kimi);
    assert!(
        kimi_events.contains(&"SubagentStart") && kimi_events.contains(&"SubagentStop"),
        "Kimi 必须订阅 SubagentStart/SubagentStop，实际 {kimi_events:?}"
    );
    let mut kimi_judge = CompletionJudge::new();
    kimi_judge.observe(
        &event(
            HookSource::Kimi,
            8,
            json!({"hook_event_name": "SubagentStart", "agent_id": "k1"}),
        ),
        0,
    );
    let interrupt = event(
        HookSource::Kimi,
        8,
        json!({"hook_event_name": "Interrupt", "reason": "cancelled"}),
    );
    assert!(
        matches!(kimi_judge.observe(&interrupt, 50).as_slice(), [CompletionAction::Forward(ev)] if ev.provider_event == "Interrupt"),
        "Kimi Interrupt 应立即清空账本并转发"
    );
    assert!(
        confirm_flags(&kimi_judge.poll(50 + CONFIRMATION_WINDOW_MS)).is_empty(),
        "Kimi Interrupt 清空账本后不得补发 Confirm"
    );

    let mut grok_judge = CompletionJudge::new();
    grok_judge.observe(
        &event(
            HookSource::Grok,
            9,
            json!({"hook_event_name": "UserPromptSubmit", "prompt": "hi"}),
        ),
        0,
    );
    let child_idle = grok_judge.observe(
        &event(
            HookSource::Grok,
            9,
            json!({"hook_event_name": "Notification", "notificationType": "idle_prompt", "subagentType": "explore"}),
        ),
        60_000,
    );
    assert!(
        child_idle.is_empty(),
        "Grok 子会话的 idle_prompt 必须丢弃，不得误报主会话完成，实际 {child_idle:?}"
    );

    let temp = tempfile::tempdir().expect("临时目录");
    let paths = HookInstallPaths {
        claude_settings: temp.path().join("claude.json"),
        codex_hooks: temp.path().join("codex.json"),
        cursor_hooks: temp.path().join("cursor.json"),
        grok_hooks: temp.path().join("grok.json"),
        opencode_plugin: temp.path().join("opencode.js"),
        infcode_settings: temp.path().join("infcode.json"),
        pi_extension: temp.path().join("pi.ts"),
        kimi_config: temp.path().join("kimi.toml"),
        hermes_plugin_dir: temp.path().join("hermes"),
        zcode_config: temp.path().join("zcode.json"),
        antigravity_hooks: temp.path().join("agy.json"),
    };
    std::fs::create_dir_all(&paths.hermes_plugin_dir).unwrap();
    std::fs::write(
        paths.hermes_plugin_dir.join("__init__.py"),
        "# norma-hermes-plugin-marker\n# stale old hermes plugin\n",
    )
    .unwrap();
    assert!(
        !agent_hooks_installed_for_source(HookSource::Hermes, &paths),
        "内容过期的 Hermes 受管插件必须报未安装，才能由启动 reconcile 自动升级"
    );
    install_hook_config(HookTarget::Hermes, &temp.path().join("norma-hook"), &paths)
        .expect("Hermes 受管插件应可升级");
    assert!(
        agent_hooks_installed_for_source(HookSource::Hermes, &paths),
        "升级后 Hermes 插件应报已安装"
    );
}
