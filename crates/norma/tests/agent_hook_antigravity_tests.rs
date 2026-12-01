//! Antigravity CLI hooks.json 安装与事件归一化。
use norma::agent_hook::{
    agent_hooks_installed_for_source, install_hook_config, observe_conversation, parse_hook_event,
    passive_stdout, task_state_for_provider_event, uninstall_hook_config, AgentHookTaskState,
    ConversationObservationKind, HookInstallPaths, HookSource, HookTarget,
};
use norma::protocol::AgentProfile;
use serde_json::json;
use std::fs;
use std::path::Path;

fn paths(root: &Path) -> HookInstallPaths {
    HookInstallPaths {
        claude_settings: root.join("claude.json"),
        codex_hooks: root.join("codex.json"),
        cursor_hooks: root.join("cursor.json"),
        grok_hooks: root.join("grok.json"),
        opencode_plugin: root.join("opencode.js"),
        infcode_settings: root.join("infcode.json"),
        pi_extension: root.join("pi.ts"),
        kimi_config: root.join("kimi.toml"),
        hermes_plugin_dir: root.join("hermes"),
        zcode_config: root.join("zcode.json"),
        antigravity_hooks: root.join("gemini/config/hooks.json"),
    }
}

/// 安装只写入 norma-agent-hook，并保留用户已有的其他具名钩子。
///
/// 数据构造：hooks.json 已有 lint-checker；命令路径为临时目录下的 norma-hook。
/// 过程：安装、再安装一次、卸载。
/// 预期：lint-checker 仍在；六个事件都指向 forward --source antigravity；
/// PreToolUse 使用 matcher 组，SessionStart 是扁平 handler；重复安装不翻倍；
/// 卸载只删 norma-agent-hook。
#[test]
fn install_merges_named_hook_and_uninstall_leaves_user_hooks() {
    let temp = tempfile::tempdir().expect("应创建临时目录");
    let hook_paths = paths(temp.path());
    fs::create_dir_all(hook_paths.antigravity_hooks.parent().expect("应有父目录"))
        .expect("应创建配置目录");
    fs::write(
        &hook_paths.antigravity_hooks,
        r#"{"lint-checker":{"PostToolUse":[{"matcher":"run_command","hooks":[{"command":"./lint.sh"}]}]}}"#,
    )
    .expect("应写入用户钩子");
    let command = temp.path().join("norma-hook");
    install_hook_config(HookTarget::Antigravity, &command, &hook_paths).expect("安装应成功");
    install_hook_config(HookTarget::Antigravity, &command, &hook_paths).expect("重复安装应成功");
    assert!(
        agent_hooks_installed_for_source(HookSource::Antigravity, &hook_paths),
        "六个事件都写上之后应视为已安装"
    );
    let root: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&hook_paths.antigravity_hooks).expect("应能读回 hooks.json"),
    )
    .expect("hooks.json 必须是 JSON");
    assert!(
        root.get("lint-checker").is_some(),
        "用户的 lint-checker 必须保留"
    );
    let named = root
        .get("norma-agent-hook")
        .expect("必须写入 norma-agent-hook");
    let session = named
        .get("SessionStart")
        .and_then(|value| value.as_array())
        .expect("SessionStart 必须是数组");
    assert_eq!(session.len(), 1, "重复安装不得把 SessionStart handler 翻倍");
    assert!(
        session[0]["command"]
            .as_str()
            .unwrap_or("")
            .contains("forward --source antigravity"),
        "SessionStart 必须转发 antigravity 来源"
    );
    assert!(
        named["PreToolUse"][0]["matcher"].as_str() == Some("*"),
        "PreToolUse 必须包在 matcher 组里"
    );
    uninstall_hook_config(HookTarget::Antigravity, &hook_paths).expect("卸载应成功");
    let after: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&hook_paths.antigravity_hooks).expect("卸载后文件应还在"),
    )
    .expect("卸载后仍是 JSON");
    assert!(
        after.get("norma-agent-hook").is_none(),
        "卸载必须删掉受管钩子"
    );
    assert!(after.get("lint-checker").is_some(), "卸载不得删用户钩子");
    assert!(
        !agent_hooks_installed_for_source(HookSource::Antigravity, &hook_paths),
        "卸载后不得仍报已安装"
    );
}

/// 同名但不是 Norma 命令的钩子拒绝覆盖。
///
/// 数据构造：norma-agent-hook.SessionStart 的 command 是 ./other.sh。
/// 预期：安装返回错误，文件内容不变。
#[test]
fn install_refuses_unmanaged_hook_with_the_same_name() {
    let temp = tempfile::tempdir().expect("应创建临时目录");
    let hook_paths = paths(temp.path());
    fs::create_dir_all(hook_paths.antigravity_hooks.parent().expect("应有父目录"))
        .expect("应创建配置目录");
    let original = r#"{"norma-agent-hook":{"SessionStart":[{"command":"./other.sh"}]}}"#;
    fs::write(&hook_paths.antigravity_hooks, original).expect("应写入非受管钩子");
    let error = install_hook_config(
        HookTarget::Antigravity,
        &temp.path().join("norma-hook"),
        &hook_paths,
    )
    .expect_err("非受管同名钩子必须拒绝覆盖");
    assert!(
        error.to_string().contains("unmanaged"),
        "错误必须说明拒绝覆盖: {error}"
    );
    assert_eq!(
        fs::read_to_string(&hook_paths.antigravity_hooks).expect("文件应保留"),
        original,
        "拒绝覆盖时不得改写用户文件"
    );
}

/// camelCase 载荷要归一成卡片状态，工具名来自 toolCall.name。
///
/// 数据构造：conversationId、lastUserInput、toolCall.name=run_command、
/// Stop 的 terminationReason=ERROR / USER_CANCELED / NO_TOOL_CALL。
/// 预期：PreInvocation 归一成 UserPromptSubmit 并进入 Thinking，提示进入会话；
/// PostInvocation 保持原名；PreToolUse 为 RunningTool(run_command)；
/// ERROR 为 Failed，USER_CANCELED 为 Ended，NO_TOOL_CALL 为 Done。
/// 负断言：不得把会话标成 Hermes，PostInvocation 不得当成用户消息。
#[test]
fn camel_case_events_map_to_task_states() {
    let thinking = parse_hook_event(
        HookSource::Antigravity,
        7,
        json!({
            "hookEventName": "PreInvocation",
            "conversationId": "ec33ebf9-0cba-4100-8142-c61503f6c587",
            "lastUserInput": "fix the test"
        }),
    )
    .expect("PreInvocation 应可解析");
    assert_eq!(
        thinking.profile,
        AgentProfile::Antigravity,
        "profile 必须是 Antigravity"
    );
    assert_ne!(thinking.profile, AgentProfile::Hermes, "不得误标为 Hermes");
    assert_eq!(
        thinking.provider_event, "UserPromptSubmit",
        "PreInvocation 必须归一成 UserPromptSubmit，派活确认和标题才认这个事件"
    );
    let observed = observe_conversation(&thinking);
    assert_eq!(
        observed.as_ref().map(|item| item.kind),
        Some(ConversationObservationKind::UserMessage),
        "提交提示必须进入会话用户消息"
    );
    assert_eq!(
        observed.as_ref().and_then(|item| item.text.as_deref()),
        Some("fix the test"),
        "会话正文必须取 lastUserInput"
    );
    assert_eq!(
        thinking.session_id.as_deref(),
        Some("ec33ebf9-0cba-4100-8142-c61503f6c587"),
        "会话 ID 必须取 conversationId"
    );
    assert_eq!(
        task_state_for_provider_event(&thinking),
        Some(AgentHookTaskState::Thinking),
        "PreInvocation 必须进入思考"
    );
    assert_eq!(
        norma::agent_hook::extract_prompt_text(&thinking.raw_json).as_deref(),
        Some("fix the test"),
        "提示文本必须取 lastUserInput"
    );

    let post = parse_hook_event(
        HookSource::Antigravity,
        7,
        json!({"hookEventName": "PostInvocation"}),
    )
    .expect("PostInvocation 应可解析");
    assert_eq!(
        post.provider_event, "PostInvocation",
        "PostInvocation 不是新的用户提交"
    );
    assert_eq!(
        observe_conversation(&post),
        None,
        "PostInvocation 不得记成用户消息"
    );

    let running = parse_hook_event(
        HookSource::Antigravity,
        7,
        json!({
            "hookEventName": "PreToolUse",
            "toolCall": {"name": "run_command", "args": {"CommandLine": "cargo test"}}
        }),
    )
    .expect("PreToolUse 应可解析");
    assert_eq!(
        task_state_for_provider_event(&running),
        Some(AgentHookTaskState::RunningTool {
            tool_name: Some("run_command".into())
        }),
        "工具名必须来自 toolCall.name"
    );

    let failed =
        state(json!({"hookEventName": "Stop", "terminationReason": "ERROR", "error": "boom"}));
    assert!(
        matches!(
            failed.as_ref(),
            Some(AgentHookTaskState::Failed { message }) if message == "boom"
        ),
        "ERROR 必须失败并带上 error: {failed:?}"
    );
    let ended = state(json!({"hookEventName": "Stop", "terminationReason": "USER_CANCELED"}));
    assert_eq!(ended, Some(AgentHookTaskState::Ended), "用户取消必须结束");
    let done = state(json!({"hookEventName": "Stop", "terminationReason": "NO_TOOL_CALL"}));
    assert_eq!(done, Some(AgentHookTaskState::Done), "正常停止必须完成");
}

/// PreToolUse 不写 stdout；Stop 写非 continue 的 decision；其他事件写空对象。
///
/// 数据构造：三种 hookEventName。
/// 预期：PreToolUse 为 None；Stop 为 proceed；PostToolUse 为 {{}}。
#[test]
fn passive_stdout_does_not_decide_pre_tool_use() {
    assert_eq!(
        passive_stdout(&json!({"hookEventName": "PreToolUse"})),
        None,
        "PreToolUse 必须保持空 stdout，避免 1.4.1+ 把 {{}} 当成拒绝"
    );
    assert_eq!(
        passive_stdout(&json!({"hookEventName": "Stop"})).as_deref(),
        Some(r#"{"decision":"proceed"}"#),
        "Stop 必须允许结束，且不得是 continue"
    );
    assert_eq!(
        passive_stdout(&json!({"hookEventName": "PostToolUse"})).as_deref(),
        Some("{}"),
        "PostToolUse 写空对象即可"
    );
}

fn state(raw: serde_json::Value) -> Option<AgentHookTaskState> {
    let event = parse_hook_event(HookSource::Antigravity, 7, raw).expect("事件应可解析");
    task_state_for_provider_event(&event)
}
