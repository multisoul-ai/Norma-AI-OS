use super::*;
use canvas::CanvasRect;
use norma::agent_hook::{parse_hook_event, HookSource, CONFIRMATION_WINDOW_MS};
use serde_json::json;

/// 场景：复现今日真机日志 node_id=4 (Antigravity) 误报现场——
///   主会话发起后台 subagent 后发 Stop(fullyIdle=false)，期间子会话发 SessionStart/PreInvocation/Stop，
///   主会话随后续跑 PreInvocation(invocationNum=1) 并最终发 Stop(fullyIdle=true)。
/// 数据构造：
///   Antigravity 卡 1 张；主会话 main-conv，子会话 child-conv-1；
///   t=0 主会话 SessionStart + PreInvocation(0)；t=100 主 Stop(fullyIdle=false)；
///   t=200~400 子会话完整生命周期（含 Stop(fullyIdle=true)）；
///   t=1500 主会话 PreInvocation(1) + Stop(fullyIdle=true)；t=1500+800 确认窗口到期。
/// 执行过程：按时间顺序喂入 AgentHookServer 并 drain_into_runtime_at。
/// 预期结果：
///   - 正断言：仅在主会话最终 Stop(fullyIdle=true) 安静 800ms 后才产出 1 条 Done 终态任务。
///   - 负断言：子会话期间 terminal_tasks 为空、ready_node_ids 为空、events 不含 child-conv-1、
///     主会话续跑 PreInvocation(1) 不产生新的 started_tasks、卡片绑定始终是 main-conv。
#[test]
fn antigravity_subagent_and_not_idle_stop_never_trigger_false_completion() {
    let mut runtime = Runtime::new_for_workspace("/tmp/agy-subagent-e2e");
    runtime.set_pty_factory(Box::new(|_, _, _, tx| {
        Ok(Box::new(terminal::TestPtyBackend::echo(tx)))
    }));
    let node = runtime
        .spawn_agent(
            CanvasAgentProfile::Antigravity,
            CanvasRect::new(0., 0., 640., 400.),
            80,
            24,
        )
        .expect("应能创建 Antigravity 卡片");
    let (sender, receiver) = unbounded();
    let server = hook_server_for_test(receiver);
    let send = |raw| {
        sender
            .send(parse_hook_event(HookSource::Antigravity, node, raw).expect("agy hook 应可解析"))
            .expect("入队");
    };

    send(json!({"hookEventName": "SessionStart", "conversationId": "main-conv"}));
    send(
        json!({"hookEventName": "PreInvocation", "conversationId": "main-conv", "invocationNum": 0, "lastUserInput": "排查误报"}),
    );
    let start_report = server.drain_into_runtime_at(&mut runtime, None, 0);
    assert_eq!(
        start_report.started_tasks.len(),
        1,
        "主回合首轮应登记 1 次任务开始"
    );
    assert_eq!(
        runtime.agent_task_state(node),
        Some(AgentTaskState::Thinking)
    );

    // 主回合派完后台 subagent 后暂停（fullyIdle=false）
    send(
        json!({"hookEventName": "Stop", "conversationId": "main-conv", "terminationReason": "NO_TOOL_CALL", "fullyIdle": false}),
    );
    let pause = server.drain_into_runtime_at(&mut runtime, None, 100);
    assert!(
        pause.terminal_tasks.is_empty(),
        "fullyIdle=false 不得产出终态"
    );
    assert_eq!(
        runtime.agent_task_state(node),
        Some(AgentTaskState::Thinking)
    );

    // 子会话启动并结束（真实日志复现的污染序列）
    send(json!({"hookEventName": "SessionStart", "conversationId": "child-conv-1"}));
    send(
        json!({"hookEventName": "PreInvocation", "conversationId": "child-conv-1", "invocationNum": 0, "lastUserInput": "subagent work"}),
    );
    send(
        json!({"hookEventName": "Stop", "conversationId": "child-conv-1", "terminationReason": "NO_TOOL_CALL", "fullyIdle": true}),
    );
    let child_report = server.drain_into_runtime_at(&mut runtime, None, 300);
    assert!(
        child_report.terminal_tasks.is_empty(),
        "子会话 Stop 不得触发父卡完成"
    );
    assert!(
        child_report.ready_node_ids.is_empty(),
        "子会话 SessionStart 不得把父卡重置成 Ready"
    );
    assert!(
        child_report.started_tasks.is_empty(),
        "子会话 PreInvocation 不得覆盖父卡任务"
    );
    assert!(
        child_report
            .events
            .iter()
            .all(|ev| ev.session_id.as_deref() != Some("child-conv-1")),
        "子会话事件不得泄露到下游 events（防止污染 conversation_tails）"
    );
    assert_eq!(
        runtime.agent_session_id(node).as_deref(),
        Some("main-conv"),
        "父卡主会话绑定不得被子会话劫持"
    );

    // 超过 800ms 窗口仍应保持 Thinking（因为主会话 fullyIdle=false 尚未结束）
    let wait_report = server.drain_into_runtime_at(&mut runtime, None, 1_200);
    assert!(
        wait_report.terminal_tasks.is_empty(),
        "主会话未真正空闲前 800ms 轮询不得完成"
    );
    assert_eq!(
        runtime.agent_task_state(node),
        Some(AgentTaskState::Thinking)
    );

    // 主会话收到子代理汇报后继续第 2 次模型调用，随后真正完成（fullyIdle=true）
    send(
        json!({"hookEventName": "PreInvocation", "conversationId": "main-conv", "invocationNum": 1, "lastUserInput": "排查误报"}),
    );
    let followup = server.drain_into_runtime_at(&mut runtime, None, 1_500);
    assert!(
        followup.started_tasks.is_empty(),
        "同一回合的工具续跑 PreInvocation(invocationNum=1) 不得重复记为新任务开始"
    );
    send(
        json!({"hookEventName": "Stop", "conversationId": "main-conv", "terminationReason": "NO_TOOL_CALL", "fullyIdle": true}),
    );
    let opening = server.drain_into_runtime_at(&mut runtime, None, 2_000);
    assert!(
        opening.terminal_tasks.is_empty(),
        "真正 Stop 当帧只开确认窗口"
    );
    let settled = server.drain_into_runtime_at(&mut runtime, None, 2_000 + CONFIRMATION_WINDOW_MS);
    assert_eq!(
        settled.terminal_tasks.len(),
        1,
        "主会话真正空闲并过窗口后才应产出唯一一次完成"
    );
    assert_eq!(
        settled.terminal_tasks[0].settled_state,
        AgentTaskState::Done
    );
    assert_eq!(runtime.agent_task_state(node), Some(AgentTaskState::Done));
    runtime.kill_all();
}

/// 场景：全 11 种智能体通过生产 drain 管道，在 SubagentStart 活跃期间收到主 Stop 都不误报完成；
///   子会话在活跃期发 SessionStart/Stop 也不劫持父会话。
/// 数据构造：遍历全部 11 种 profile，均执行：主会话启动+提问 → SubagentStart → 子会话污染 → 主 Stop → +800ms → SubagentStop → 主 Stop → +800ms。
/// 预期结果：
///   - 正断言：全部 11 种智能体仅在 SubagentStop + 主 Stop + 800ms 后各产出恰好 1 条 Done 终态。
///   - 负断言：子代理活跃期及子会话污染期间均无任何 terminal_tasks，主会话 session_id 始终不变。
#[test]
fn all_eleven_profiles_end_to_end_drain_blocks_subagent_false_completion() {
    let cases = [
        (CanvasAgentProfile::Claude, HookSource::Claude, "session_id"),
        (CanvasAgentProfile::Codex, HookSource::Codex, "session_id"),
        (
            CanvasAgentProfile::Cursor,
            HookSource::Cursor,
            "conversation_id",
        ),
        (CanvasAgentProfile::Grok, HookSource::Grok, "session_id"),
        (
            CanvasAgentProfile::OpenCode,
            HookSource::OpenCode,
            "session_id",
        ),
        (
            CanvasAgentProfile::InfCode,
            HookSource::InfCode,
            "session_id",
        ),
        (CanvasAgentProfile::Kimi, HookSource::Kimi, "session_id"),
        (CanvasAgentProfile::ZCode, HookSource::ZCode, "session_id"),
        (CanvasAgentProfile::Pi, HookSource::Pi, "session_id"),
        (CanvasAgentProfile::Hermes, HookSource::Hermes, "session_id"),
        (
            CanvasAgentProfile::Antigravity,
            HookSource::Antigravity,
            "conversationId",
        ),
    ];
    for (profile, source, sk) in cases {
        let mut runtime = Runtime::new_for_workspace("/tmp/all-profiles-subagent");
        runtime.set_pty_factory(Box::new(|_, _, _, tx| {
            Ok(Box::new(terminal::TestPtyBackend::echo(tx)))
        }));
        let node = runtime
            .spawn_agent(profile, CanvasRect::new(0., 0., 640., 400.), 80, 24)
            .expect("创建卡片");
        let (sender, receiver) = unbounded();
        let server = hook_server_for_test(receiver);
        let send = |raw| {
            sender
                .send(parse_hook_event(source, node, raw).expect("解析"))
                .expect("入队");
        };
        let stop_raw = |sid: &str| match source {
            HookSource::Grok => {
                json!({"hook_event_name": "Stop", sk: sid, "reason": "end_turn", "backgroundTasks": []})
            }
            HookSource::Antigravity => {
                json!({"hookEventName": "Stop", sk: sid, "terminationReason": "NO_TOOL_CALL", "fullyIdle": true})
            }
            HookSource::Cursor => json!({"hook_event_name": "stop", sk: sid}),
            _ => json!({"hook_event_name": "Stop", sk: sid, "background_tasks": []}),
        };
        let start_name = if source == HookSource::Cursor {
            "sessionStart"
        } else {
            "SessionStart"
        };
        let prompt_name = match source {
            HookSource::Cursor => "beforeSubmitPrompt",
            HookSource::Antigravity => "PreInvocation",
            _ => "UserPromptSubmit",
        };
        let sub_start_name = if source == HookSource::Cursor {
            "subagentStart"
        } else {
            "SubagentStart"
        };
        let sub_stop_name = if source == HookSource::Cursor {
            "subagentStop"
        } else {
            "SubagentStop"
        };

        send(json!({"hook_event_name": start_name, sk: "main-s"}));
        send(json!({"hook_event_name": prompt_name, sk: "main-s", "prompt": "do work"}));
        server.drain_into_runtime_at(&mut runtime, None, 0);
        assert_eq!(
            runtime.agent_task_state(node),
            Some(AgentTaskState::Thinking),
            "{profile:?} 应进入 Thinking"
        );

        // 启动 subagent（带独立子 session_id，模拟 Codex thread-spawn / 通用子会话）
        send(json!({"hook_event_name": sub_start_name, sk: "child-s", "agent_id": "sub-a"}));
        // 子会话发 SessionStart + Stop 试图串台
        send(json!({"hook_event_name": start_name, sk: "child-s"}));
        send(stop_raw("child-s"));
        // 主会话也暂停发 Stop
        send(stop_raw("main-s"));

        let during = server.drain_into_runtime_at(&mut runtime, None, 100);
        assert!(
            during.terminal_tasks.is_empty(),
            "{profile:?}: 子代理活跃期不得误报完成"
        );
        let after_window =
            server.drain_into_runtime_at(&mut runtime, None, 100 + CONFIRMATION_WINDOW_MS);
        assert!(
            after_window.terminal_tasks.is_empty(),
            "{profile:?}: 子代理未结束过 800ms 仍不得完成"
        );
        assert_eq!(
            runtime.agent_session_id(node).as_deref(),
            Some("main-s"),
            "{profile:?}: 主会话不得被 child-s 改写"
        );

        // subagent 结束，主会话最终 Stop
        send(json!({"hook_event_name": sub_stop_name, sk: "child-s", "agent_id": "sub-a"}));
        send(stop_raw("main-s"));
        let opened = server.drain_into_runtime_at(&mut runtime, None, 2_000);
        assert!(
            opened.terminal_tasks.is_empty(),
            "{profile:?}: 最终 Stop 当帧只开确认窗口"
        );
        let done = server.drain_into_runtime_at(&mut runtime, None, 2_000 + CONFIRMATION_WINDOW_MS);
        assert_eq!(
            done.terminal_tasks.len(),
            1,
            "{profile:?}: 真正完成后应产出唯一一条终态"
        );
        assert_eq!(
            done.terminal_tasks[0].settled_state,
            AgentTaskState::Done,
            "{profile:?}: 终态应为 Done"
        );
        runtime.kill_all();
    }
}
