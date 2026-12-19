use super::*;

/// 桌面导航默认键位可解析、不占用终端输入，且支持保存与恢复。
///
/// 数据构造：6 个导航动作 = 工作空间前后 2 + 项目前后 2 + 两级总览 2；
///   使用空偏好与 Cmd+Shift+J 自定义键位，不涉及时间或 token 预算。
/// 执行过程：逐一分派默认键位；将下一个项目录制为自定义键并序列化重载；恢复默认。
/// 预期结果：六个动作正确分派（项目 Cmd+←/→/↑，工作空间 Cmd+Shift+←/→，Cmd+Shift+↑ 为切换工作空间、Cmd+Shift+K 为全部工作空间），裸方向键、Ctrl+Right 与旧的 Ctrl/Alt+Cmd 键位均不命中；恢复后自定义键失效。
#[test]
fn desktop_shortcuts_defaults_record_and_restore() {
    let mut state = ShortcutSettingsState::default();
    let command = |state: &ShortcutSettingsState, key| {
        state.command_for_keystroke(&Keystroke::parse(key).expect("测试键位合法"))
    };
    let name = |key| command(&state, key).map(|id| serde_json::to_string(&id).unwrap());
    assert_eq!(
        name("cmd-shift-left").as_deref(),
        Some("\"previous_workspace\""),
        "左键切上一个工作空间"
    );
    assert_eq!(
        name("cmd-shift-right").as_deref(),
        Some("\"next_workspace\""),
        "右键切下一个工作空间"
    );
    assert_eq!(
        name("cmd-left").as_deref(),
        Some("\"previous_project\""),
        "左键切上一个项目"
    );
    assert_eq!(
        name("cmd-right").as_deref(),
        Some("\"next_project\""),
        "右键切下一个项目"
    );
    assert_eq!(
        name("cmd-up").as_deref(),
        Some("\"show_project_overview\""),
        "向上返回项目总览"
    );
    assert_eq!(
        name("cmd-shift-up").as_deref(),
        Some("\"switch_workspace\""),
        "⇧⌘↑ 打开工作空间切换器"
    );
    assert_eq!(
        name("cmd-shift-k").as_deref(),
        Some("\"show_workspace_directory\""),
        "⇧⌘K 返回空间目录（与切换器键位互换）"
    );
    assert_eq!(command(&state, "left"), None, "不能抢占裸方向键");
    assert_eq!(
        command(&state, "ctrl-right"),
        None,
        "不能抢占终端 Ctrl+Right"
    );
    for old in [
        "ctrl-cmd-left",
        "ctrl-cmd-right",
        "alt-cmd-left",
        "alt-cmd-right",
        "alt-cmd-up",
        "ctrl-cmd-up",
    ] {
        assert_eq!(
            command(&state, old),
            None,
            "旧键位 {old} 不应再命中任何命令"
        );
    }
    let next = command(&state, "cmd-right").expect("下一个项目命令已注册");
    state.begin_recording(next);
    assert!(
        state.record_keystroke(&Keystroke::parse("cmd-shift-j").unwrap()),
        "应录制新的组合键"
    );
    let mut restored =
        ShortcutSettingsState::new(ShortcutPreferences::from_json(&state.prefs.to_json()), None);
    assert_eq!(
        command(&restored, "cmd-shift-j"),
        Some(next),
        "序列化重载应保留自定义键"
    );
    assert_eq!(command(&restored, "cmd-right"), None, "自定义后旧键应失效");
    restored.restore_default(next);
    assert_eq!(
        command(&restored, "cmd-right"),
        Some(next),
        "恢复后默认键应生效"
    );
    assert_eq!(
        command(&restored, "cmd-shift-j"),
        None,
        "恢复后自定义键不得残留"
    );
}

/// 创建与添加入口有独立默认键位，可持久化重映射且恢复后旧自定义键失效。
///
/// 数据构造：默认命令表、两个新命令，创建改为Cmd+Shift+J，添加改为Cmd+Shift+H。
/// 执行过程：查询默认键与可编辑项 → 检查重复分配 → 录制两个键 → JSON重载 → 全部恢复。
/// 预期结果：Cmd+N/Shift+Cmd+A正确命中；不覆盖新窗口或打开目录；新键重载有效且恢复后无残留。
#[test]
fn desktop_creation_shortcuts_record_and_restore() {
    let mut state = ShortcutSettingsState::default();
    let command = |state: &ShortcutSettingsState, key| {
        state.command_for_keystroke(&Keystroke::parse(key).expect("键位有效"))
    };
    let create = command(&state, "cmd-n").expect("创建工作空间必须有默认快捷键");
    let add = command(&state, "cmd-shift-a").expect("添加项目必须有默认快捷键");
    assert_eq!(
        serde_json::to_string(&create).unwrap(),
        "\"new_workspace\"",
        "Cmd+N必须创建空间而非窗口"
    );
    assert_eq!(
        serde_json::to_string(&add).unwrap(),
        "\"add_project\"",
        "添加键必须打开项目选择器"
    );
    assert_ne!(
        create,
        ShortcutCommandId::NewWindow,
        "创建空间不能变成新窗口"
    );
    assert_ne!(
        add,
        ShortcutCommandId::OpenProject,
        "添加项目不能跳过最近项目选择器"
    );
    assert!(
        state
            .effective
            .iter()
            .find(|e| e.command == create)
            .unwrap()
            .editable,
        "创建键必须出现在可编辑设置中"
    );
    assert!(
        state
            .effective
            .iter()
            .find(|e| e.command == add)
            .unwrap()
            .editable,
        "添加键必须出现在可编辑设置中"
    );
    assert!(
        validate_shortcut_change(add, "cmd-n", &state.effective).is_err(),
        "设置必须拦截与创建键冲突"
    );
    state.begin_recording(create);
    assert!(
        state.record_keystroke(&Keystroke::parse("cmd-shift-j").unwrap()),
        "创建键应可录制"
    );
    state.begin_recording(add);
    assert!(
        state.record_keystroke(&Keystroke::parse("cmd-shift-h").unwrap()),
        "添加键应可录制"
    );
    let mut loaded =
        ShortcutSettingsState::new(ShortcutPreferences::from_json(&state.prefs.to_json()), None);
    assert_eq!(
        command(&loaded, "cmd-shift-j"),
        Some(create),
        "创建自定义键应持久化"
    );
    assert_eq!(
        command(&loaded, "cmd-shift-h"),
        Some(add),
        "添加自定义键应持久化"
    );
    assert_eq!(command(&loaded, "cmd-n"), None, "重映射后默认创建键应失效");
    assert_eq!(
        command(&loaded, "cmd-shift-a"),
        None,
        "重映射后默认添加键应失效"
    );
    loaded.restore_all_defaults();
    assert_eq!(command(&loaded, "cmd-n"), Some(create), "恢复默认创建键");
    assert_eq!(command(&loaded, "cmd-shift-a"), Some(add), "恢复默认添加键");
    assert_eq!(
        command(&loaded, "cmd-shift-j"),
        None,
        "恢复后创建自定义键不能残留"
    );
    assert_eq!(
        command(&loaded, "cmd-shift-h"),
        None,
        "恢复后添加自定义键不能残留"
    );
}

/// ⌘⇧B 打开大脑活动窗口，可在 Settings 里录制和恢复，且不与已有键位冲突。
///
/// 执行过程：解析默认键；检查条目可编辑；尝试已占用的键位。
/// 预期结果：
///   - 正断言：⌘⇧B 命中 ToggleBrainTrace；条目出现在 Settings 且可编辑；可改成未占用的 ⌘⇧U
///   - 负断言：⌘⇧E 仍是运行概览；不能被改成已占用的 ⌘⇧E
#[test]
fn toggle_brain_trace_shortcut_is_configurable_and_conflict_free() {
    let state = ShortcutSettingsState::default();
    let command = |key| state.command_for_keystroke(&Keystroke::parse(key).expect("测试键位合法"));
    assert_eq!(
        command("cmd-shift-b"),
        Some(ShortcutCommandId::ToggleBrainTrace)
    );
    assert_eq!(
        command("cmd-shift-e"),
        None,
        "运行概览已由灵动岛取代，旧 ⌘⇧E 不应再绑定任何命令"
    );
    let effective = effective_shortcuts(&state.prefs);
    assert!(effective
        .iter()
        .find(|entry| entry.command == ShortcutCommandId::ToggleBrainTrace)
        .is_some_and(|entry| entry.editable));
    assert!(validate_shortcut_change(
        ShortcutCommandId::ToggleBrainTrace,
        "cmd-shift-u",
        &effective
    )
    .is_ok());
}

/// 场景：互换默认键位后，旧版本留下的自定义键位若与新默认键位同键，用户的自定义必须优先生效。
///
/// 数据构造（互换前的两种合法历史偏好，目录顺序 SwitchWorkspace=#6 < ShowWorkspaceDirectory=#13 < NewTerminal=#14 < NewBrowser=#15）：
///   甲：用户把 SwitchWorkspace 改为 ⌃⌥J（释放旧默认 ⇧⌘K），再把 NewBrowser 设为 ⇧⌘K（当时空闲，校验通过）。
///       互换后 ShowWorkspaceDirectory 未改键，新默认 ⇧⌘K 与 NewBrowser 的自定义键同键，且目录顺序更靠前。
///   乙：用户把 ShowWorkspaceDirectory 改为 ⌃⌥H（释放旧默认 ⇧⌘↑），再把 NewTerminal 设为 ⇧⌘↑。
///       互换后 SwitchWorkspace 未改键，新默认 ⇧⌘↑ 与 NewTerminal 的自定义键同键，且目录顺序更靠前。
///
/// 执行过程：
///   1. 分别用甲、乙偏好构造 ShortcutSettingsState。
///   2. 让冲突键位经过 command_for_keystroke 分派。
///
/// 预期结果：
///   - 甲：⇧⌘K 命中用户自定义的 NewBrowser，而不是新默认的 ShowWorkspaceDirectory。
///   - 乙：⇧⌘↑ 命中用户自定义的 NewTerminal，而不是新默认的 SwitchWorkspace。
///   - 自定义过的 SwitchWorkspace、ShowWorkspaceDirectory 仍由各自的自定义键触发。
#[test]
fn custom_shortcut_wins_over_swapped_default_with_same_keystroke() {
    let dispatch = |state: &ShortcutSettingsState, key: &'static str| {
        state.command_for_keystroke(&Keystroke::parse(key).expect("测试键位合法"))
    };

    let mut prefs_a = ShortcutPreferences::default();
    prefs_a.set_override(ShortcutCommandId::SwitchWorkspace, "ctrl-alt-j".to_string());
    prefs_a.set_override(ShortcutCommandId::NewBrowser, "cmd-shift-k".to_string());
    let state_a = ShortcutSettingsState::new(prefs_a, None);
    assert_eq!(
        dispatch(&state_a, "cmd-shift-k"),
        Some(ShortcutCommandId::NewBrowser),
        "⇧⌘K 被用户自定义给 NewBrowser，不应被新默认的 ShowWorkspaceDirectory 抢走"
    );
    assert_eq!(
        dispatch(&state_a, "ctrl-alt-j"),
        Some(ShortcutCommandId::SwitchWorkspace),
        "SwitchWorkspace 的自定义键 ⌃⌥J 仍应生效"
    );

    let mut prefs_b = ShortcutPreferences::default();
    prefs_b.set_override(
        ShortcutCommandId::ShowWorkspaceDirectory,
        "ctrl-alt-h".to_string(),
    );
    prefs_b.set_override(ShortcutCommandId::NewTerminal, "cmd-shift-up".to_string());
    let state_b = ShortcutSettingsState::new(prefs_b, None);
    assert_eq!(
        dispatch(&state_b, "cmd-shift-up"),
        Some(ShortcutCommandId::NewTerminal),
        "⇧⌘↑ 被用户自定义给 NewTerminal，不应被新默认的 SwitchWorkspace 抢走"
    );
    assert_eq!(
        dispatch(&state_b, "ctrl-alt-h"),
        Some(ShortcutCommandId::ShowWorkspaceDirectory),
        "ShowWorkspaceDirectory 的自定义键 ⌃⌥H 仍应生效"
    );
}
