//! InfCode hooks：Claude 式 command hooks 写入 `~/.infcode/settings.json`。
use norma::agent_hook::{
    agent_hooks_installed_for_source, hook_events_for_source, install_hook_config,
    observe_conversation, parse_hook_event, uninstall_hook_config, AgentHookEvent,
    CompletionAction, CompletionJudge, HookInstallPaths, HookSource, HookTarget,
    CONFIRMATION_WINDOW_MS,
};
use std::path::Path;

fn paths_in(dir: &Path) -> HookInstallPaths {
    HookInstallPaths {
        claude_settings: dir.join("claude.json"),
        codex_hooks: dir.join("codex.json"),
        cursor_hooks: dir.join("cursor.json"),
        grok_hooks: dir.join("grok.json"),
        opencode_plugin: dir.join("opencode.js"),
        infcode_settings: dir.join(".infcode").join("settings.json"),
        pi_extension: dir.join("pi-agent/extensions/norma-agent-hook.ts"),
        kimi_config: dir.join("kimi-home").join("config.toml"),
        hermes_plugin_dir: dir.join("hermes/plugins/norma-agent-hook"),
        antigravity_hooks: dir.join("gemini/config/hooks.json"),
        zcode_config: dir.join("zcode").join("config.json"),
    }
}

/// 场景：全新环境安装 InfCode hooks。
/// 数据构造：临时目录；command = `<tmp>/norma-hook`；
/// 事件列表 = InfCode settings.json 文档事件（含 PermissionRequest / Subagent* / Turn*）。
/// 过程：install_hook_config(InfCode) → 读 settings.json → uninstall。
/// 预期：正断言每个事件各有 1 条 Norma forward --source infcode 命令，且检测为已安装；
/// 负断言：不得写入 OpenCode JS 插件路径；卸载后不得再报已安装。
#[test]
fn infcode_installs_claude_style_command_hooks_into_settings_json() {
    let temp = tempfile::tempdir().expect("应创建临时目录");
    let paths = paths_in(temp.path());
    let bin = temp.path().join("norma-hook");
    std::fs::write(&bin, b"hook").expect("应写入 hook 二进制占位");

    install_hook_config(HookTarget::InfCode, &bin, &paths).expect("InfCode 安装应成功");
    assert!(
        paths.infcode_settings.is_file(),
        "应写入 ~/.infcode/settings.json"
    );
    assert!(
        !paths.opencode_plugin.exists(),
        "InfCode 不得走 OpenCode JS 插件路径"
    );
    assert!(
        agent_hooks_installed_for_source(HookSource::InfCode, &paths),
        "安装后应检测为已安装"
    );

    let root: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&paths.infcode_settings).unwrap())
            .expect("settings.json 应为合法 JSON");
    let events = hook_events_for_source(HookSource::InfCode);
    assert_eq!(
        events.len(),
        12,
        "InfCode 事件应为其 settings.json 文档集，不得静默退回 OpenCode 的 8 项"
    );
    assert!(
        events.contains(&"PermissionRequest") && events.contains(&"TurnStart"),
        "InfCode 事件集须含 PermissionRequest 与 TurnStart"
    );
    assert!(
        !events.contains(&"StopFailure"),
        "InfCode settings hooks 文档未列 StopFailure，不得误装"
    );
    for event in events {
        let command = root["hooks"][event][0]["hooks"][0]["command"]
            .as_str()
            .expect("应有 command");
        assert!(
            command.contains("norma-hook") && command.contains("forward --source infcode"),
            "{event} 应含 Norma InfCode hook 命令，实际={command}"
        );
    }

    uninstall_hook_config(HookTarget::InfCode, &paths).expect("卸载应成功");
    assert!(
        !agent_hooks_installed_for_source(HookSource::InfCode, &paths),
        "卸载后不得再报已安装"
    );
}

/// 场景：用户已有 InfCode settings.json 时安装/卸载 Norma hooks。
/// 数据构造：settings 含自定义键 `{"keepMe":true,"hooks":{}}`。
/// 过程：install → uninstall。
/// 预期：正断言 keepMe 在安装与卸载后仍在；负断言不得整文件覆盖成仅 hooks。
#[test]
fn infcode_install_and_uninstall_preserve_user_settings_fields() {
    let temp = tempfile::tempdir().expect("应创建临时目录");
    let paths = paths_in(temp.path());
    let bin = temp.path().join("norma-hook");
    std::fs::write(&bin, b"hook").expect("应写入 hook 二进制占位");
    std::fs::create_dir_all(paths.infcode_settings.parent().expect("父目录")).expect("建目录");
    std::fs::write(
        &paths.infcode_settings,
        "{\n  \"keepMe\": true,\n  \"hooks\": {}\n}\n",
    )
    .expect("写入用户 settings");

    install_hook_config(HookTarget::InfCode, &bin, &paths).expect("安装应成功");
    let after_install = std::fs::read_to_string(&paths.infcode_settings).expect("读取");
    assert!(
        after_install.contains("keepMe"),
        "安装后必须保留用户字段 keepMe，实际={after_install}"
    );
    assert!(
        after_install.contains("forward --source infcode"),
        "安装后应写入 Norma InfCode hook"
    );

    uninstall_hook_config(HookTarget::InfCode, &paths).expect("卸载应成功");
    let after_uninstall = std::fs::read_to_string(&paths.infcode_settings).expect("读取");
    assert!(
        after_uninstall.contains("keepMe"),
        "卸载后必须保留用户字段 keepMe，实际={after_uninstall}"
    );
    assert!(
        !after_uninstall.contains("forward --source infcode"),
        "卸载后不得残留 Norma InfCode hook"
    );
}

fn infcode_event(node: u64, name: &str) -> AgentHookEvent {
    let mut raw = serde_json::json!({
        "hook_event_name": name,
        "session_id": format!("session-{node}"),
    });
    if name == "Stop" {
        raw["last_assistant_message"] = format!("reply-{node}").into();
    }
    parse_hook_event(HookSource::InfCode, node, raw).expect("InfCode 事件应可解析")
}

/// 两张卡在 100ms 同时 Stop，TurnEnd 分别早到和晚到 20ms。
/// 原窗口到期时每张卡只确认自己的 Stop 一次，重复的 TurnEnd 不得再次发布回复。
#[test]
fn infcode_turn_end_preserves_each_stop_and_reply_once() {
    let mut judge = CompletionJudge::new();
    for node in [1, 2] {
        judge.observe(&infcode_event(node, "UserPromptSubmit"), 0);
    }
    judge.observe(&infcode_event(1, "TurnEnd"), 80);
    for node in [1, 2] {
        judge.observe(&infcode_event(node, "Stop"), 100);
    }
    judge.observe(&infcode_event(2, "TurnEnd"), 120);
    let due = 100 + CONFIRMATION_WINDOW_MS;
    assert!(judge.poll(due - 1).is_empty(), "不得提前发布回复");
    let mut replies = judge
        .poll(due)
        .into_iter()
        .map(|action| {
            let CompletionAction::Confirm {
                event,
                background_unsettled: false,
            } = action
            else {
                panic!("窗口结束应确认已结清的 Stop");
            };
            let reply = observe_conversation(&event).expect("Stop 应保留回复");
            (event.node_id, reply.text)
        })
        .collect::<Vec<_>>();
    replies.sort();
    assert_eq!(
        replies,
        vec![(1, Some("reply-1".into())), (2, Some("reply-2".into()))],
        "两种顺序都应各发布一次原始回复"
    );
    let late = judge.observe(&infcode_event(2, "TurnEnd"), due + 1);
    assert!(
        matches!(late.as_slice(), [CompletionAction::Forward(event)] if event.provider_event == "TurnEnd"),
        "迟到的 TurnEnd 只能透传，不能再次发布 Stop"
    );
    assert!(
        judge.poll(due * 2).is_empty(),
        "迟到的 TurnEnd 不得重复确认"
    );
}

/// Stop 后 20ms 收到新输入、回合开始或工具活动，随后到达的 TurnEnd
/// 不得恢复旧窗口或自行触发成功。下一次 Stop 仍应正常确认。
#[test]
fn infcode_real_activity_still_cancels_pending_stop() {
    for activity in ["UserPromptSubmit", "TurnStart", "PreToolUse", "PostToolUse"] {
        let mut judge = CompletionJudge::new();
        judge.observe(&infcode_event(1, "UserPromptSubmit"), 0);
        judge.observe(&infcode_event(1, "Stop"), 100);
        judge.observe(&infcode_event(1, activity), 120);
        let end = judge.observe(&infcode_event(1, "TurnEnd"), 140);
        assert!(
            matches!(end.as_slice(), [CompletionAction::Forward(_)]),
            "{activity} 后的 TurnEnd 不能单独确认完成"
        );
        let due = 100 + CONFIRMATION_WINDOW_MS;
        assert!(judge.poll(due).is_empty(), "{activity} 应取消旧确认");
        judge.observe(&infcode_event(1, "Stop"), due);
        assert!(
            matches!(
                judge.poll(due + CONFIRMATION_WINDOW_MS).as_slice(),
                [CompletionAction::Confirm { .. }]
            ),
            "{activity} 后的新 Stop 应确认一次"
        );
    }
}
