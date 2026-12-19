use super::*;

/// 场景：指令输入快捷键默认 Cmd+K，支持录制、保存偏好和恢复。
///
/// 数据构造：空偏好使用 Cmd+K；替换为未占用的 Ctrl+Alt+K；Cmd+Shift+K留给工作空间切换。
/// 执行过程：读取默认值，录制替代键，序列化并重新读取偏好，恢复默认。
/// 预期结果：新键可找到聚焦指令；旧键录制后失效；恢复后新键失效、Cmd+K 生效。
#[test]
fn command_input_shortcut_can_be_changed_and_restored() {
    let mut state = ShortcutSettingsState::default();
    let original = Keystroke::parse("cmd-k").expect("有效默认快捷键");
    let replacement = Keystroke::parse("ctrl-alt-k").expect("有效替代快捷键");
    assert_eq!(
        state.command_for_keystroke(&original),
        Some(ShortcutCommandId::FocusCommandInput),
        "Cmd+K 应聚焦指令框"
    );
    state.begin_recording(ShortcutCommandId::FocusCommandInput);
    assert!(state.record_keystroke(&replacement), "快捷键录制应成功");
    let persisted = ShortcutPreferences::from_json(&state.prefs.to_json());
    let mut restored = ShortcutSettingsState::new(persisted, None);
    assert_eq!(
        restored.command_for_keystroke(&replacement),
        Some(ShortcutCommandId::FocusCommandInput),
        "替代快捷键应随偏好保存"
    );
    assert_eq!(
        restored.command_for_keystroke(&original),
        None,
        "原默认键不应继续占用"
    );
    restored.restore_default(ShortcutCommandId::FocusCommandInput);
    assert_eq!(
        restored.command_for_keystroke(&original),
        Some(ShortcutCommandId::FocusCommandInput),
        "恢复默认后 Cmd+K 应生效"
    );
    assert_eq!(
        restored.command_for_keystroke(&replacement),
        None,
        "恢复后替代键应释放"
    );
}

/// Cards 快速创建默认键位：六类可运行卡片必须按产品顺序占用 Cmd+1 到 Cmd+6。
///
/// 数据构造（含关键数值的推导过程）：
///   card shortcut count = 6（Terminal + Claude + Codex + Cursor + OpenCode + Grok）
///   first slot          = 1（Terminal）
///   last slot           = 6（Grok）
///   expected range      = Cmd+1..Cmd+6（6 - 1 + 1 = 6 个连续键位）
///
/// 执行过程（逐步说明系统如何处理）：
///   1. 使用空偏好构造 effective_shortcuts，确保没有用户 override 干扰。
///   2. 逐一读取六类卡片创建命令的 current_keystroke。
///   3. 同时检查 Terminal 与 Cursor 不再占用旧的 Cmd+N / Cmd+Shift+C。
///
/// 预期结果：
///   - 正断言：Terminal、Claude、Codex、Cursor、OpenCode、Grok 依次为 Cmd+1 到 Cmd+6。
///   - 负断言：Terminal 不再是 Cmd+N，Cursor 不再是 Cmd+Shift+C。
#[test]
fn test_card_creation_defaults_use_cmd_1_through_cmd_6_in_product_order() {
    let effective = effective_shortcuts(&ShortcutPreferences::default());

    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewTerminal),
        Some("cmd-1"),
        "Terminal 默认应使用 Cmd+1，作为第一类可运行卡片"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewClaudeAgent),
        Some("cmd-2"),
        "Claude 默认应使用 Cmd+2，紧随 Terminal"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewCodexAgent),
        Some("cmd-3"),
        "Codex 默认应使用 Cmd+3，不能与 Claude 对调"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewCursorAgent),
        Some("cmd-4"),
        "Cursor 默认应使用 Cmd+4，不能继续占用复制相关组合键"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewOpenCodeAgent),
        Some("cmd-5"),
        "OpenCode 默认应使用 Cmd+5"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewGrokAgent),
        Some("cmd-6"),
        "Grok 默认应使用 Cmd+6，补齐连续的六个创建键位"
    );
    assert_ne!(
        shortcut_for(&effective, ShortcutCommandId::NewTerminal),
        Some("cmd-n"),
        "Terminal 切换到 Cmd+1 后不应继续报告旧默认 Cmd+N"
    );
    assert_ne!(
        shortcut_for(&effective, ShortcutCommandId::NewCursorAgent),
        Some("cmd-shift-c"),
        "Cursor 切换到 Cmd+4 后不应继续报告旧默认 Cmd+Shift+C"
    );
}

/// 快捷键默认注册表：当前 app 命令应全部从 registry 暴露，Settings 入口采用 macOS 习惯的 Cmd+,。
///
/// 数据构造（含关键数值的推导过程）：
///   editable command count = 17
///     NewWindow / NewTerminal / NewBrowser / CopyCardContent / OpenProject / OpenPreviewFile /
///     NewClaudeAgent / NewCodexAgent / NewCursorAgent / NewOpenCodeAgent / NewGrokAgent / DeleteCard /
///     ReflowLayout / ToggleMasterLayout / ExitFocus / ToggleSettings / VoiceInteraction
///   default assigned count = 16（除 NewBrowser 外均有默认键位）
///   read-only behavior count >= 4（Paste / Arrow navigation / Space pan / PTY input）
///
/// 执行过程（逐步说明系统如何处理）：
///   1. default_shortcut_entries() 返回所有设置页可展示项
///   2. effective_shortcuts(default prefs) 计算默认有效快捷键
///   3. 查询关键命令的默认键位、可编辑性与只读行为
///
/// 预期结果：
///   - 正断言：NewWindow、NewTerminal、DeleteCard、ToggleSettings、VoiceInteraction 等命令存在且默认键位正确
///   - 正断言：VoiceInteraction 可编辑，且不在只读行为列表
///   - 正断言：五种 Agent 均有连续的 Cmd+2 到 Cmd+6 默认创建快捷键
///   - 负断言：Cmd+V 不应作为可编辑命令出现，避免覆盖 paste 路由
#[test]
fn test_shortcut_registry_contains_defaults_and_read_only_behaviors() {
    let prefs = ShortcutPreferences::default();
    let effective = effective_shortcuts(&prefs);

    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewWindow),
        Some("cmd-shift-n"),
        "New Window 默认应使用 Cmd+Shift+N 打开独立启动页窗口"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewTerminal),
        Some("cmd-1"),
        "New Terminal 默认应使用 Cmd+1"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::DeleteCard),
        Some("cmd-d"),
        "Delete Card 默认应使用 Cmd+D"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::SplitRight),
        Some("cmd-\\"),
        "Split Right 默认应使用 Cmd+\\，避开已占用的 Cmd+D"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::SplitDown),
        Some("cmd-shift-\\"),
        "Split Down 默认应使用 Cmd+Shift+\\"
    );
    assert_eq!(
        entry_for(&effective, ShortcutCommandId::SplitRight).category,
        "settings.layout",
        "Split Right 应归类在 Layout 分组"
    );
    assert_eq!(
        entry_for(&effective, ShortcutCommandId::SplitDown).category,
        "settings.layout",
        "Split Down 应归类在 Layout 分组"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::ToggleSettings),
        Some("cmd-,"),
        "Settings 默认入口应使用 macOS 习惯的 Cmd+,"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::ExitFocus),
        Some("cmd-escape"),
        "ExitFocus 默认应使用 cmd-escape，避免与 PTY Esc 输入冲突"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::VoiceInteraction),
        Some("cmd-e"),
        "Voice Interaction 默认应使用 Cmd+E，且可在 Settings 中重新录制"
    );
    let voice_entry = entry_for(&effective, ShortcutCommandId::VoiceInteraction);
    assert_eq!(
        voice_entry.category, "common.voice",
        "Voice Interaction 应归类在 Voice，Settings 才会出现在语音命令分组"
    );
    assert!(
        voice_entry.editable,
        "Voice Interaction 应允许用户在 Settings 中改键"
    );
    assert!(
        !read_only_behaviors()
            .iter()
            .any(|behavior| behavior.title == "shortcuts.voice_interaction"),
        "Voice Interaction 已可配置，不应继续出现在只读行为列表"
    );
    let delete_entry = entry_for(&effective, ShortcutCommandId::DeleteCard);
    assert_eq!(
        delete_entry.category, "common.cards",
        "Delete Card 应归类在 Cards，Settings 才会出现在卡片命令分组"
    );
    assert_eq!(
        delete_entry.title, "shortcuts.delete_card",
        "Delete Card 应使用明确标题，避免和复制/关闭等命令混淆"
    );
    assert!(
        delete_entry.editable,
        "Delete Card 应允许用户在 Settings 中改键"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewClaudeAgent),
        Some("cmd-2"),
        "New Claude Agent 默认应使用 Cmd+2，且可在 Settings 中重新录制"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewCodexAgent),
        Some("cmd-3"),
        "New Codex Agent 默认应使用 Cmd+3，且可在 Settings 中重新录制"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewCursorAgent),
        Some("cmd-4"),
        "New Cursor Agent 默认应使用 Cmd+4，且可在 Settings 中重新录制"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewOpenCodeAgent),
        Some("cmd-5"),
        "New OpenCode Agent 默认应使用 Cmd+5，且可在 Settings 中重新录制"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewGrokAgent),
        Some("cmd-6"),
        "New Grok Agent 默认应使用 Cmd+6，且可在 Settings 中重新录制"
    );
    assert!(
        read_only_behaviors()
            .iter()
            .any(|behavior| behavior.keystroke == "cmd-v" && behavior.title == "common.paste"),
        "Cmd+V 应作为只读 Paste 行为展示"
    );
    assert!(
        effective
            .iter()
            .all(|entry| entry.current_keystroke.as_deref() != Some("cmd-v")),
        "Cmd+V 不应成为可编辑命令默认值，否则会覆盖 paste 路由"
    );
    assert_ne!(
        shortcut_for(&effective, ShortcutCommandId::NewCursorAgent),
        Some("cmd-c"),
        "Cursor 创建快捷键不能占用 Cmd+C，否则会破坏复制选区"
    );
}

/// 快捷键偏好覆盖：用户存储的单项 override 应覆盖默认键位，未覆盖项保持默认。
///
/// 数据构造（含关键数值的推导过程）：
///   override count = 1
///   target = NewTerminal
///   old default = cmd-1
///   new value = cmd-t
///
/// 执行过程（逐步说明系统如何处理）：
///   1. 构造 ShortcutPreferences，并设置 NewTerminal -> cmd-t
///   2. 调用 effective_shortcuts
///   3. 对比 NewTerminal 与 OpenProject 的有效值
///
/// 预期结果：
///   - 正断言：NewTerminal 有效键位变为 cmd-t
///   - 正断言：OpenProject 仍为 cmd-o
///   - 负断言：NewTerminal 不应继续显示旧默认 cmd-1
#[test]
fn test_shortcut_preferences_override_one_command_without_touching_others() {
    let mut prefs = ShortcutPreferences::default();
    prefs.set_override(ShortcutCommandId::NewTerminal, "cmd-t".to_string());

    let effective = effective_shortcuts(&prefs);

    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewTerminal),
        Some("cmd-t"),
        "用户覆盖后 NewTerminal 应使用 cmd-t"
    );
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::OpenProject),
        Some("cmd-o"),
        "未覆盖的 OpenProject 应继续使用默认 cmd-o"
    );
    assert_ne!(
        shortcut_for(&effective, ShortcutCommandId::NewTerminal),
        Some("cmd-1"),
        "覆盖生效后 NewTerminal 不应继续显示默认 cmd-1"
    );
}

/// 快捷键持久化恢复：无效 JSON 或无效 keystroke 不应污染有效快捷键。
///
/// 数据构造（含关键数值的推导过程）：
///   invalid json = "{"
///   invalid keystroke override = "cmd-shift"（只有修饰键，GPUI parser 不接受）
///   fallback default for NewTerminal = cmd-1
///
/// 执行过程（逐步说明系统如何处理）：
///   1. ShortcutPreferences::from_json("{") → default
///   2. 构造包含 invalid keystroke 的 JSON 并反序列化
///   3. effective_shortcuts 忽略无效 override
///
/// 预期结果：
///   - 正断言：坏 JSON 回退 default
///   - 正断言：坏 keystroke 被忽略，NewTerminal 仍为 cmd-1
///   - 负断言：NewTerminal 不应显示无法解析的 cmd-shift
#[test]
fn test_shortcut_preferences_ignore_invalid_json_and_invalid_keystrokes() {
    let bad_json = ShortcutPreferences::from_json("{");
    let bad_keystroke = ShortcutPreferences::from_json(
        r#"{"overrides":[{"command":"new_terminal","keystroke":"cmd-shift"}]}"#,
    );

    let bad_json_effective = effective_shortcuts(&bad_json);
    let bad_keystroke_effective = effective_shortcuts(&bad_keystroke);

    assert_eq!(
        shortcut_for(&bad_json_effective, ShortcutCommandId::NewTerminal),
        Some("cmd-1"),
        "无法解析的 JSON 应回退默认 NewTerminal=cmd-1"
    );
    assert_eq!(
        shortcut_for(&bad_keystroke_effective, ShortcutCommandId::NewTerminal),
        Some("cmd-1"),
        "无法解析的 keystroke override 应被忽略并回退默认"
    );
    assert_ne!(
        shortcut_for(&bad_keystroke_effective, ShortcutCommandId::NewTerminal),
        Some("cmd-shift"),
        "无效 keystroke 不应进入有效快捷键"
    );
}

/// 快捷键冲突校验：重复可编辑命令与保留输入行为应被拒绝。
///
/// 数据构造（含关键数值的推导过程）：
///   duplicate candidate = cmd-o（OpenProject 默认已占用）
///   duplicate card candidate = cmd-d（DeleteCard 默认已占用）
///   voice candidate = cmd-e（VoiceInteraction 默认已占用）
///   reserved candidates = cmd-v / up / space
///   bare printable = a
///   valid candidate = cmd-t
///   voice reassign candidate = cmd-shift-y（cmd-shift-e 已是切换运行概览）
///
/// 执行过程（逐步说明系统如何处理）：
///   1. 以默认 effective shortcuts 调用 validate_shortcut_change
///   2. 分别检查重复、保留、裸字符、有效候选与 VoiceInteraction 改键
///
/// 预期结果：
///   - 正断言：cmd-t 可用于 NewTerminal；cmd-shift-y 可用于 VoiceInteraction
///   - 负断言：cmd-o / cmd-d / cmd-v / cmd-e(占用) / up / space / a 均不允许给 NewTerminal
#[test]
fn test_shortcut_validation_rejects_duplicates_reserved_inputs_and_bare_printables() {
    let effective = effective_shortcuts(&ShortcutPreferences::default());

    assert!(
        validate_shortcut_change(ShortcutCommandId::NewTerminal, "cmd-t", &effective).is_ok(),
        "cmd-t 未被占用，也不是保留输入，应允许分配给 NewTerminal"
    );
    assert!(
        validate_shortcut_change(ShortcutCommandId::NewTerminal, "cmd-o", &effective).is_err(),
        "cmd-o 已被 OpenProject 占用，不应允许重复分配"
    );
    assert!(
        validate_shortcut_change(ShortcutCommandId::NewTerminal, "cmd-d", &effective).is_err(),
        "cmd-d 已被 DeleteCard 占用，不应允许重复分配"
    );
    assert!(
        validate_shortcut_change(ShortcutCommandId::NewTerminal, "cmd-v", &effective).is_err(),
        "cmd-v 是 paste 保留输入，不应允许覆盖"
    );
    assert!(
        validate_shortcut_change(ShortcutCommandId::NewTerminal, "cmd-e", &effective).is_err(),
        "cmd-e 已被 VoiceInteraction 占用，不应允许重复分配"
    );
    assert!(
        validate_shortcut_change(
            ShortcutCommandId::VoiceInteraction,
            "cmd-shift-y",
            &effective
        )
        .is_ok(),
        "Voice Interaction 应允许改成未被占用的 cmd-shift-y"
    );
    assert!(
        validate_shortcut_change(ShortcutCommandId::NewTerminal, "cmd-e", &effective).is_err(),
        "cmd-e 仍属于语音，其他命令不能占用"
    );
    assert!(
        validate_shortcut_change(ShortcutCommandId::NewTerminal, "up", &effective).is_err(),
        "裸方向键属于画布导航，不应允许覆盖"
    );
    assert!(
        validate_shortcut_change(ShortcutCommandId::NewTerminal, "space", &effective).is_err(),
        "裸 Space 属于画布 pan，不应允许覆盖"
    );
    assert!(
        validate_shortcut_change(ShortcutCommandId::NewTerminal, "a", &effective).is_err(),
        "裸可打印字符会干扰终端输入，不应允许作为 app 命令快捷键"
    );
}

/// 快捷键恢复默认：单项恢复只删除目标 override，全部恢复清空所有 override。
///
/// 数据构造（含关键数值的推导过程）：
///   override count = 2
///   NewTerminal: cmd-t
///   OpenProject: cmd-p
///   after single restore count = 1
///   after restore all count = 0
///
/// 执行过程（逐步说明系统如何处理）：
///   1. 设置两个 override
///   2. restore_default(NewTerminal)
///   3. restore_all_defaults()
///
/// 预期结果：
///   - 正断言：单项恢复后 NewTerminal 回到 cmd-1，OpenProject 保持 cmd-p
///   - 正断言：全部恢复后 OpenProject 回到 cmd-o
///   - 负断言：单项恢复不应误删 OpenProject override
#[test]
fn test_shortcut_restore_one_and_restore_all_defaults() {
    let mut prefs = ShortcutPreferences::default();
    prefs.set_override(ShortcutCommandId::NewTerminal, "cmd-t".to_string());
    prefs.set_override(ShortcutCommandId::OpenProject, "cmd-p".to_string());

    prefs.restore_default(ShortcutCommandId::NewTerminal);
    let after_one = effective_shortcuts(&prefs);

    assert_eq!(
        shortcut_for(&after_one, ShortcutCommandId::NewTerminal),
        Some("cmd-1"),
        "单项恢复 NewTerminal 后应回到默认 cmd-1"
    );
    assert_eq!(
        shortcut_for(&after_one, ShortcutCommandId::OpenProject),
        Some("cmd-p"),
        "单项恢复不应误删 OpenProject 的用户 override"
    );
    assert_ne!(
        shortcut_for(&after_one, ShortcutCommandId::OpenProject),
        Some("cmd-o"),
        "单项恢复 NewTerminal 后 OpenProject 不应提前回到默认值"
    );

    prefs.restore_all_defaults();
    let after_all = effective_shortcuts(&prefs);

    assert_eq!(
        shortcut_for(&after_all, ShortcutCommandId::OpenProject),
        Some("cmd-o"),
        "全部恢复后 OpenProject 应回到默认 cmd-o"
    );
}

fn shortcut_for(entries: &[EffectiveShortcutEntry], command: ShortcutCommandId) -> Option<&str> {
    entries
        .iter()
        .find(|entry| entry.command == command)
        .and_then(|entry| entry.current_keystroke.as_deref())
}

fn entry_for(
    entries: &[EffectiveShortcutEntry],
    command: ShortcutCommandId,
) -> &EffectiveShortcutEntry {
    entries
        .iter()
        .find(|entry| entry.command == command)
        .expect("测试命令应存在于 effective shortcuts")
}

/// 场景：升级后旧偏好里残留已删除命令（运行概览、想法、想法派发）的覆盖，不能拖垮其余自定义快捷键。
///
/// 数据构造：JSON 含一条有效的 NewTerminal 覆盖，以及 toggle_run_overview、toggle_ideas、
/// {"assign_idea_to_card":3} 三条已删除命令的覆盖。
/// 执行过程：`ShortcutPreferences::from_json` 解析并生成有效快捷键表。
/// 预期结果：NewTerminal 的自定义键保留；三条旧覆盖被忽略，不报错也不清空整份偏好。
#[test]
fn removed_commands_in_saved_preferences_do_not_discard_valid_overrides() {
    let raw = r#"{"overrides":[
        {"command":"toggle_run_overview","keystroke":"cmd-shift-u"},
        {"command":"new_terminal","keystroke":"cmd-alt-t"},
        {"command":"toggle_ideas","keystroke":"cmd-shift-j"},
        {"command":{"assign_idea_to_card":3},"keystroke":"ctrl-3"}
    ]}"#;
    let prefs = ShortcutPreferences::from_json(raw);
    let effective = effective_shortcuts(&prefs);
    assert_eq!(
        shortcut_for(&effective, ShortcutCommandId::NewTerminal),
        Some("alt-cmd-t"),
        "有效的自定义快捷键必须在升级后保留"
    );
    assert_eq!(
        prefs.to_json().matches("keystroke").count(),
        1,
        "已删除命令的旧覆盖应被丢弃: {}",
        prefs.to_json()
    );
}
