//! 全 11 种智能体卡片统一的主会话 session_id 隔离门禁测试。

use canvas::{AgentProfile, CanvasRect};
use norma::agent_hook::{parse_hook_event, HookSource};
use runtime::{AgentTaskState, AgentTaskUpdate, HookSessionGate, Runtime};
use serde_json::{json, Value};

const ALL_PROFILES: [(AgentProfile, HookSource); 11] = [
    (AgentProfile::Claude, HookSource::Claude),
    (AgentProfile::Codex, HookSource::Codex),
    (AgentProfile::Cursor, HookSource::Cursor),
    (AgentProfile::Grok, HookSource::Grok),
    (AgentProfile::OpenCode, HookSource::OpenCode),
    (AgentProfile::InfCode, HookSource::InfCode),
    (AgentProfile::Kimi, HookSource::Kimi),
    (AgentProfile::ZCode, HookSource::ZCode),
    (AgentProfile::Pi, HookSource::Pi),
    (AgentProfile::Hermes, HookSource::Hermes),
    (AgentProfile::Antigravity, HookSource::Antigravity),
];

fn make_event(source: HookSource, node: u64, raw: Value) -> norma::agent_hook::AgentHookEvent {
    parse_hook_event(source, node, raw).expect("hook 事件应可解析")
}

fn sid_key(source: HookSource) -> &'static str {
    match source {
        HookSource::Antigravity => "conversationId",
        HookSource::Cursor => "conversation_id",
        _ => "session_id",
    }
}

/// 场景：全部 11 种智能体卡片在活跃回合中，子会话或嵌套 CLI 进程发出的 SessionStart/UserPromptSubmit/Stop
///   必须全部被门禁拦下，既不能改绑/拉黑主会话，也不能把父卡片标成 Ready 或 Done。
/// 数据构造：
///   依次创建 11 种 Agent 卡片，绑定 main-session 并进入 Thinking；
///   注入 child-session 的 SessionStart、UserPromptSubmit、Stop、SessionEnd；
///   随后注入 main-session 的 Stop。
/// 执行过程：
///   1. 绑定主会话并置 Thinking；
///   2. 用 classify_agent_hook_session 检测 child-session 全部生命周期事件；
///   3. 检测 main-session 的 Stop；
///   4. 卡片进入 Done（非活跃）后，再检测被记录过的 child-session 与全新 new-session 的 SessionStart。
///
/// 预期结果：
///   - 正断言：child-session 全部生命周期事件均返回 Drop；主会话绑定保持 main-session；
///     main-session 的 Stop 返回 AcceptMain；空闲后全新 new-session 的 SessionStart 允许换绑（AcceptMain）。
///   - 负断言：已被拒收的 child-session 即使卡片空闲也不得复活接管父卡片。
#[test]
fn all_eleven_profiles_reject_foreign_subagent_sessions_during_active_turn() {
    for (profile, source) in ALL_PROFILES {
        let mut runtime = Runtime::new_for_workspace("/tmp/session-gate-test");
        runtime.set_pty_factory(Box::new(|_, _, _, tx| {
            Ok(Box::new(terminal::TestPtyBackend::echo(tx)))
        }));
        let node = runtime
            .spawn_agent(profile, CanvasRect::new(0., 0., 640., 400.), 80, 24)
            .expect("应能创建 Agent 卡片");
        let sk = sid_key(source);

        let main_start = make_event(
            source,
            node,
            json!({"hook_event_name": "SessionStart", sk: "main-session"}),
        );
        assert_eq!(
            runtime.classify_agent_hook_session(&main_start, false),
            HookSessionGate::AcceptMain,
            "{profile:?}: 首次主会话 SessionStart 应放行"
        );
        runtime.apply_agent_task_update(AgentTaskUpdate {
            node_id: node,
            profile,
            provider_event: "UserPromptSubmit".into(),
            to: AgentTaskState::Thinking,
            task_title: Some("主任务".into()),
            session_id: Some("main-session".into()),
        });

        for event_name in ["SessionStart", "UserPromptSubmit", "Stop", "SessionEnd"] {
            let mut raw = json!({"hook_event_name": event_name, sk: "child-session"});
            if source == HookSource::Cursor {
                raw["hook_event_name"] = json!(match event_name {
                    "SessionStart" => "sessionStart",
                    "UserPromptSubmit" => "beforeSubmitPrompt",
                    "Stop" => "stop",
                    _ => "sessionEnd",
                });
            }
            let ev = make_event(source, node, raw);
            assert_eq!(
                runtime.classify_agent_hook_session(&ev, false),
                HookSessionGate::Drop,
                "{profile:?}: 活跃回合内陌生 child-session 的 {event_name} 必须丢弃"
            );
        }
        assert_eq!(
            runtime.agent_session_id(node).as_deref(),
            Some("main-session"),
            "{profile:?}: 子会话事件不得改写主会话绑定"
        );

        let main_stop = make_event(
            source,
            node,
            json!({"hook_event_name": if source == HookSource::Cursor { "stop" } else { "Stop" }, sk: "main-session"}),
        );
        assert_eq!(
            runtime.classify_agent_hook_session(&main_stop, false),
            HookSessionGate::AcceptMain,
            "{profile:?}: 主会话自己的 Stop 仍必须正常放行"
        );

        runtime.apply_agent_task_update(AgentTaskUpdate {
            node_id: node,
            profile,
            provider_event: "Stop".into(),
            to: AgentTaskState::Done,
            task_title: None,
            session_id: Some("main-session".into()),
        });

        let zombie_child = make_event(
            source,
            node,
            json!({"hook_event_name": if source == HookSource::Cursor { "sessionStart" } else { "SessionStart" }, sk: "child-session"}),
        );
        assert_eq!(
            runtime.classify_agent_hook_session(&zombie_child, false),
            HookSessionGate::Drop,
            "{profile:?}: 已被识别并拦截过的 child-session 在空闲后也不得接管主卡片"
        );

        let fresh_new = make_event(
            source,
            node,
            json!({"hook_event_name": if source == HookSource::Cursor { "sessionStart" } else { "SessionStart" }, sk: "fresh-new-session"}),
        );
        assert_eq!(
            runtime.classify_agent_hook_session(&fresh_new, false),
            HookSessionGate::AcceptMain,
            "{profile:?}: 空闲态收到全新会话 SessionStart（如 /new）应允许正常换绑"
        );
        runtime.kill_all();
    }
}

/// 场景：SubagentStart/SubagentStop 即使携带子 thread session_id 也必须放行（AcceptSubagentActivity），
///   且子代理工具事件或 SubagentStart 不得改写父卡片的主会话绑定。
/// 数据构造：Codex 卡已绑定 main-thread，收到 child-thread 的 SubagentStart 和 PreToolUse。
/// 预期结果：
///   - 正断言：SubagentStart 返回 AcceptSubagentActivity；活跃态子线程 PreToolUse 返回 AcceptSubagentActivity；
///     主会话绑定仍为 main-thread。
///   - 负断言：子线程 session_id 不得替换 main-thread；空闲态迟到子线程 PreToolUse 返回 Drop。
#[test]
fn subagent_tracking_and_tool_activity_do_not_overwrite_main_session_binding() {
    let mut runtime = Runtime::new_for_workspace("/tmp/session-gate-subagent");
    runtime.set_pty_factory(Box::new(|_, _, _, tx| {
        Ok(Box::new(terminal::TestPtyBackend::echo(tx)))
    }));
    let node = runtime
        .spawn_agent(
            AgentProfile::Codex,
            CanvasRect::new(0., 0., 640., 400.),
            80,
            24,
        )
        .expect("Codex 卡");
    runtime.apply_agent_task_update(AgentTaskUpdate {
        node_id: node,
        profile: AgentProfile::Codex,
        provider_event: "UserPromptSubmit".into(),
        to: AgentTaskState::Thinking,
        task_title: Some("主任务".into()),
        session_id: Some("main-thread".into()),
    });

    let sub_start = make_event(
        HookSource::Codex,
        node,
        json!({"hook_event_name": "SubagentStart", "session_id": "child-thread"}),
    );
    assert_eq!(
        runtime.classify_agent_hook_session(&sub_start, false),
        HookSessionGate::AcceptSubagentActivity,
        "子线程 SubagentStart 必须放行给判定器，不得按普通陌生事件丢弃"
    );
    let sub_tool = make_event(
        HookSource::Codex,
        node,
        json!({"hook_event_name": "PreToolUse", "session_id": "child-thread", "tool_name": "Read"}),
    );
    assert_eq!(
        runtime.classify_agent_hook_session(&sub_tool, false),
        HookSessionGate::AcceptSubagentActivity,
        "活跃回合内子会话工具活动应透传为子代理活动"
    );
    assert_eq!(
        runtime.agent_session_id(node).as_deref(),
        Some("main-thread"),
        "主会话绑定不得被子线程覆盖"
    );

    runtime.apply_agent_task_update(AgentTaskUpdate {
        node_id: node,
        profile: AgentProfile::Codex,
        provider_event: "Stop".into(),
        to: AgentTaskState::Done,
        task_title: None,
        session_id: Some("main-thread".into()),
    });
    assert_eq!(
        runtime.classify_agent_hook_session(&sub_tool, false),
        HookSessionGate::Drop,
        "卡片空闲且账本空闲时，迟到的陌生子会话工具活动必须丢弃"
    );
    runtime.kill_all();
}
