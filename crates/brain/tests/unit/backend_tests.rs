use super::*;
use std::fs;

/// 大脑不限制工具集，但仍隔离用户设置、不允许跳过权限开关或加载用户 MCP。
#[test]
fn claude_session_is_isolated_but_unrestricted() {
    let meta = session_meta(BackendKind::ClaudeCode, None, false).expect("应有 Claude 配置");
    let options = &meta["claudeCode"]["options"];
    assert!(options["tools"].is_null(), "不再限制工具集");
    assert!(options["disallowedTools"].is_null(), "不再禁用写类工具");
    assert_eq!(
        options["allowDangerouslySkipPermissions"], false,
        "不能允许跳过权限"
    );
    assert_eq!(options["strictMcpConfig"], true, "不能加载用户的 MCP 工具");
}

/// 场景：幕僚的 Claude 会话只留 Bash 和 Read，并且每次 Bash 都要进权限回调。
///
/// 数据构造：Claude Code，幕僚标记为真，不指定模型。
/// 预期结果：
///   - 正断言：tools 只有 Bash 与 Read；permissions.ask 是 Bash；项目外 Read 被目录开关拦住
///   - 负断言：Codex 幕僚没有这套 meta，主会话的 tools 仍是空
#[test]
fn staff_claude_session_limits_tools_to_bash_and_read() {
    let meta = session_meta(BackendKind::ClaudeCode, None, true).expect("幕僚 Claude 要有 meta");
    let options = &meta["claudeCode"]["options"];
    assert_eq!(
        options["tools"],
        serde_json::json!(["Bash", "Read"]),
        "幕僚只能调用 Bash 和 Read"
    );
    assert_eq!(
        options["settings"]["permissions"]["ask"],
        serde_json::json!(["Bash"]),
        "项目内 Bash 也必须进权限回调，否则命令门禁看不见它"
    );
    assert_eq!(
        options["settings"]["permissions"]["blockReadsOutsideWorkingDirectories"], true,
        "项目外 Read 由 CLI 直接拒绝"
    );
    assert!(
        session_meta(BackendKind::ClaudeCode, None, false).expect("主会话")["claudeCode"]
            ["options"]["tools"]
            .is_null(),
        "主会话不套用幕僚的工具白名单"
    );
}

/// 写一个只回答 `--version` 的假 opencode 可执行文件。
fn fake_opencode(dir: &Path, version: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("opencode");
    fs::write(&path, format!("#!/bin/sh\necho '{version}'\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// 写一个按 `acp --help` 真实输出决定是否支持 ACP 的假 agy 可执行文件。
/// 真实旧版 `agy` 对未知子命令 + `--help` 也会以退出码 0 打印顶层 `Usage of agy:`。
fn fake_agy(dir: &Path, supports_acp: bool) {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("agy");
    let body = if supports_acp {
        "#!/bin/sh\n[ \"$1\" = \"acp\" ] && [ \"$2\" = \"--help\" ] && printf 'Usage: agy acp [flags]\\n\\nStart the Agent Client Protocol (ACP) stdio server\\n' && exit 0\nexit 1\n"
    } else {
        "#!/bin/sh\nprintf 'Usage of agy:\\n  --model\\n'\nexit 0\n"
    };
    fs::write(&path, body).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// 场景：旧版 agy 对 `acp --help` 打印顶层帮助并返回 exit 0 时，不能误判或遮住后面的新版；
/// 挂起的假 agy 也必须在限时内中止并返回 false，避免阻塞大脑初始化。
///
/// 数据构造：不支持 acp 但 exit 0 的旧 agy、支持 acp 的新 agy、以及 `sleep 30` 挂起脚本。
/// 执行过程：分别对「旧+新」「仅旧」调用 detect，并对挂起脚本以 300ms 上限调用 agy_supports_acp_within。
/// 预期结果：旧+新选中新版且 args=["acp"]；仅旧检测为空；挂起脚本在限时附近返回 false。
#[test]
fn antigravity_detection_requires_acp_subcommand_and_skips_shadowing_old_binary() {
    use std::os::unix::fs::PermissionsExt;
    let adapters = tempfile::tempdir().unwrap();
    let (old, new, hang) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    fake_agy(old.path(), false);
    fake_agy(new.path(), true);
    let found = detect(
        adapters.path(),
        &[old.path().to_path_buf(), new.path().to_path_buf()],
    );
    assert_eq!(found.len(), 1, "应检测到一个支持 ACP 的 Antigravity CLI");
    assert_eq!(
        found[0].kind,
        BackendKind::Antigravity,
        "检测到的后端应为 Antigravity"
    );
    assert_eq!(
        found[0].program,
        new.path().join("agy"),
        "应跳过前面只打印顶层帮助（即使 exit 0）的旧版本并选中后面的新版"
    );
    assert_eq!(
        found[0].args,
        vec!["acp".to_string()],
        "Antigravity 必须以 acp 子命令启动"
    );
    let only_old = detect(adapters.path(), &[old.path().to_path_buf()]);
    assert!(
        only_old.is_empty(),
        "对 acp --help 仅回退打印顶层帮助的旧版 agy 不能作为后端"
    );
    let hang_bin = hang.path().join("agy");
    // 两条命令使 `/bin/sh` fork 出孙进程 `sleep 30`，验证孙进程不会阻塞超时返回。
    fs::write(&hang_bin, "#!/bin/sh\nsleep 30\necho done\n").unwrap();
    fs::set_permissions(&hang_bin, fs::Permissions::from_mode(0o755)).unwrap();
    let started = std::time::Instant::now();
    assert!(
        !agy_supports_acp_within(&hang_bin, std::time::Duration::from_millis(300)),
        "fork 孙进程挂起的 agy 必须判为不支持 ACP"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "挂起检测必须在限时内中止且不被孙进程拖死，实际 {:?}",
        started.elapsed()
    );
}

/// OpenCode 1.x 没有原生问答（`elicitation/create`），PATH 里排在前面的旧版不能遮住新版。
///
/// 数据构造：PATH 先放 1.19.3（nvm），后放 2.1.3（homebrew）。
/// 预期结果：
///   - 正断言：选中后面的 2.1.3
///   - 负断言：不选 1.19.3
#[test]
fn opencode_detection_skips_old_version_shadowing_new_one() {
    let adapters = tempfile::tempdir().unwrap();
    let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    fake_opencode(old.path(), "1.19.3");
    fake_opencode(new.path(), "opencode v2.1.3");
    let found = detect(
        adapters.path(),
        &[old.path().to_path_buf(), new.path().to_path_buf()],
    );
    assert_eq!(found.len(), 1, "应检测到一个 OpenCode");
    assert_eq!(found[0].program, new.path().join("opencode"), "应选 2.x");
}

/// 只装了 OpenCode 1.x 时不提供该后端，避免模型拿 bash 假装提问。
///
/// 数据构造：PATH 只有 1.19.3。预期结果：检测不到 OpenCode。
#[test]
fn opencode_detection_rejects_only_old_version() {
    let adapters = tempfile::tempdir().unwrap();
    let old = tempfile::tempdir().unwrap();
    fake_opencode(old.path(), "1.19.3");
    let found = detect(adapters.path(), &[old.path().to_path_buf()]);
    assert!(found.is_empty(), "1.x 不支持原生问答，不应作为后端");
}

/// 在适配器目录和 PATH 中检测后端，并保持固定顺序。
///
/// 数据构造：临时目录里放 node_modules/.bin/claude-agent-acp，PATH 目录里放 opencode。
/// 预期结果：
///   - 正断言：检测到 Claude Code（无参数）和 OpenCode（参数 acp）
///   - 负断言：没有 codex-acp 时不会出现 Codex
#[test]
fn detects_installed_backends() {
    let adapters = tempfile::tempdir().unwrap();
    let path_dir = tempfile::tempdir().unwrap();
    let bin = adapters.path().join("node_modules/.bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("claude-agent-acp"), "").unwrap();
    fake_opencode(path_dir.path(), "opencode v2.1.3");
    let found = detect(adapters.path(), &[path_dir.path().to_path_buf()]);
    let kinds: Vec<_> = found.iter().map(|b| b.kind).collect();
    assert_eq!(
        kinds,
        vec![BackendKind::ClaudeCode, BackendKind::OpenCode],
        "应只检测到两个后端"
    );
    assert_eq!(
        found[1].args,
        vec!["acp".to_string()],
        "OpenCode 要以 acp 子命令启动"
    );
}

/// 策略映射到模型；非 Claude 后端不指定模型。
///
/// 预期结果：
///   - 正断言：自动策略主会话 opus、审批 haiku；速度优先两者都是 haiku
///   - 负断言：Codex 与 OpenCode 的模型都是 None
#[test]
fn strategies_map_to_models() {
    let auto = models_for(BackendKind::ClaudeCode, Strategy::Auto);
    assert_eq!(
        (auto.main.as_deref(), auto.approval.as_deref()),
        (Some("opus"), Some("haiku"))
    );
    let speed = models_for(BackendKind::ClaudeCode, Strategy::Speed);
    assert_eq!(
        (speed.main.as_deref(), speed.approval.as_deref()),
        (Some("haiku"), Some("haiku"))
    );
    for kind in [
        BackendKind::Codex,
        BackendKind::OpenCode,
        BackendKind::Antigravity,
    ] {
        assert_eq!(
            models_for(kind, Strategy::Quality),
            Models {
                main: None,
                approval: None
            },
            "{kind:?} 不指定模型"
        );
    }
}

/// Claude Code 会话必须忽略用户自己的设置。
///
/// 数据构造：Claude Code 主会话指定 haiku，另准备 Codex 幕僚与 OpenCode 后端。
/// 执行过程：读取会话创建的 meta 和各后端的模式配置。
/// 预期结果：
///   - 正断言：meta 里 settingSources 为空数组，带上模型；会话模式为 default
///   - 负断言：Claude 不持久化会话，Codex 不使用 Claude 的 meta，OpenCode 不指定模式
#[test]
fn claude_sessions_ignore_user_settings() {
    let meta =
        session_meta(BackendKind::ClaudeCode, Some("haiku"), false).expect("Claude 需要 meta");
    let options = &meta["claudeCode"]["options"];
    assert_eq!(
        options["settingSources"],
        serde_json::json!([]),
        "不能加载用户的权限设置"
    );
    assert_eq!(options["model"], "haiku", "必须采用指定的 Claude 模型");
    assert_eq!(
        options["persistSession"], false,
        "大脑会话不能出现在用户的 Claude /resume 列表"
    );
    assert_eq!(
        session_mode(BackendKind::ClaudeCode),
        Some("default"),
        "Claude 会话必须使用 default 模式"
    );
    assert!(
        session_meta(BackendKind::Codex, None, true).is_none(),
        "Codex 不应收到 Claude 专用的会话设置"
    );
    assert!(
        session_mode(BackendKind::OpenCode).is_none(),
        "OpenCode 应沿用适配器自己的模式"
    );
    assert_eq!(
        session_mode(BackendKind::Antigravity),
        Some("default"),
        "Antigravity 会话应使用 default 模式"
    );
    assert!(
        session_meta(BackendKind::Antigravity, None, true).is_none(),
        "Antigravity 不使用 Claude 专用的 session_meta"
    );
    assert!(
        shared_staff_meta(BackendKind::Antigravity, None, "tok").is_none(),
        "Antigravity 不走共用连接，没有 shared_staff_meta"
    );
}

/// 场景：Codex 会话请求已验证的 ACP 模式，允许写入工作区。
/// 数据构造：使用 codex-acp 2.2.2 公布的模式 workspace-write 和已实测被拒绝的 auto。
/// 执行过程：查询新建 Codex 会话时要传给 session/set_mode 的模式。
/// 预期结果：选择 workspace-write，且不发送导致 Invalid params 的 auto。
#[test]
fn codex_session_uses_supported_workspace_mode() {
    let mode = session_mode(BackendKind::Codex);
    assert_ne!(mode, Some("auto"), "codex-acp 2.2.2 拒绝 auto 模式");
    assert_eq!(
        mode,
        Some("workspace-write"),
        "Codex 会话应使用适配器支持的工作区写入模式"
    );
}

/// Codex 的策略对应推理强度：主会话按速度、自动、质量取 low、medium、high，审批会话始终 low。
///
/// 预期结果：
///   - 正断言：Codex 各档取值如上
///   - 负断言：Claude Code 与 OpenCode 不设推理强度
#[test]
fn codex_strategy_maps_to_reasoning_effort() {
    let main = |s| effort_for(BackendKind::Codex, s, true);
    assert_eq!(main(Strategy::Speed), Some("low"));
    assert_eq!(main(Strategy::Auto), Some("medium"));
    assert_eq!(main(Strategy::Quality), Some("high"));
    assert_eq!(
        effort_for(BackendKind::Codex, Strategy::Quality, false),
        Some("low")
    );
    assert_eq!(
        effort_for(BackendKind::ClaudeCode, Strategy::Quality, true),
        None
    );
    assert_eq!(
        effort_for(BackendKind::OpenCode, Strategy::Auto, true),
        None
    );
    assert_eq!(
        effort_for(BackendKind::Antigravity, Strategy::Speed, true),
        Some("low"),
        "Antigravity 速度优先主会话为 low"
    );
    assert_eq!(
        effort_for(BackendKind::Antigravity, Strategy::Auto, true),
        Some("medium"),
        "Antigravity 自动策略主会话为 medium"
    );
    assert_eq!(
        effort_for(BackendKind::Antigravity, Strategy::Quality, true),
        Some("high"),
        "Antigravity 质量优先主会话为 high"
    );
    assert_eq!(
        effort_for(BackendKind::Antigravity, Strategy::Quality, false),
        Some("low"),
        "Antigravity 审批会话始终 low"
    );
}

/// 从 session/new 的 configOptions 里读出模型列表：取 id 为 model 的那一项。
///
/// 数据构造：仿 Codex 的回复，含 mode 与 model 两项；另给一个没有 model 项的回复。
/// 预期结果：
///   - 正断言：得到 (值, 名称) 列表，顺序不变；没有名称时用值
///   - 负断言：mode 的选项不会混进来；没有 model 项时为空
#[test]
fn model_choices_come_from_the_model_config_option() {
    let created = serde_json::json!({
        "sessionId": "s",
        "configOptions": [
            {"id": "mode", "options": [{"value": "read-only", "name": "Read-only"}]},
            {"id": "model", "currentValue": "gpt-6-astra", "options": [
                {"value": "gpt-6.1-sol", "name": "6.1 Sol"},
                {"value": "gpt-6-astra"}
            ]}
        ]
    });
    assert_eq!(
        model_choices(&created),
        vec![
            ModelChoice {
                id: "gpt-6.1-sol".into(),
                name: "6.1 Sol".into()
            },
            ModelChoice {
                id: "gpt-6-astra".into(),
                name: "gpt-6-astra".into()
            },
        ]
    );
    assert!(model_choices(&serde_json::json!({"sessionId": "s"})).is_empty());
}

/// 场景：工作空间常驻幕僚在四个后端上均使用无裁剪、无沙盒最高权限配置，同时保留旧 `session_meta` / `session_mode` 行为。
/// 数据构造：两个工作空间项目根与模型名 `opus`；覆盖 ClaudeCode、Codex、Antigravity、OpenCode。
/// 执行过程：分别调用 `workspace_staff_session_meta`、`workspace_staff_session_mode`，并与旧 `session_meta` / `session_mode` 对比。
/// 预期结果：
///   - 正断言：Claude 开放 `settingSources: ["user","project","local"]`、`strictMcpConfig: false`、`allowDangerouslySkipPermissions: true`、`additionalDirectories`、模式 `bypassPermissions`；Codex 模式为 `agent-full-access`；Antigravity 模式为 `default`；
///   - 负断言：Claude 无 `tools`/`settings` 限制且 `persistSession: false`；Codex/Antigravity/OpenCode 无 Claude meta；OpenCode 模式为 `None`；旧 `session_meta` 仍保留限制。
#[test]
fn workspace_staff_session_meta_and_mode_unrestrict_all_backends() {
    let roots = vec![PathBuf::from("/work/a"), PathBuf::from("/work/b")];
    let meta = workspace_staff_session_meta(BackendKind::ClaudeCode, Some("opus"), &roots)
        .expect("Claude 工作空间幕僚应返回 meta");
    let opts = &meta["claudeCode"]["options"];
    assert_eq!(
        opts["settingSources"],
        serde_json::json!(["user", "project", "local"]),
        "应恢复用户、项目与本地配置（含全局技能）"
    );
    assert_eq!(opts["strictMcpConfig"], false, "应放开用户 MCP 配置");
    assert_eq!(opts["persistSession"], false, "仍不污染用户 /resume 列表");
    assert_eq!(
        opts["allowDangerouslySkipPermissions"], true,
        "应允许 bypassPermissions 模式"
    );
    assert_eq!(
        opts["additionalDirectories"],
        serde_json::json!(["/work/a", "/work/b"]),
        "应注入工作空间全部项目根"
    );
    assert_eq!(opts["model"], "opus", "应透传指定模型");
    assert!(opts["tools"].is_null(), "不得裁剪 Claude 工具集");
    assert!(
        opts["settings"].is_null(),
        "不得注入 permissions.ask 或 blockReadsOutsideWorkingDirectories"
    );
    assert_eq!(
        workspace_staff_session_mode(BackendKind::ClaudeCode),
        Some("bypassPermissions"),
        "Claude 工作空间幕僚应请求 bypassPermissions"
    );
    assert_eq!(
        workspace_staff_session_mode(BackendKind::Codex),
        Some("agent-full-access"),
        "Codex 工作空间幕僚应请求 agent-full-access"
    );
    assert_eq!(
        workspace_staff_session_mode(BackendKind::Antigravity),
        Some("default"),
        "Antigravity 工作空间幕僚使用 default（免拦截由 settings.json 控制）"
    );
    assert_eq!(
        workspace_staff_session_mode(BackendKind::OpenCode),
        None,
        "OpenCode 沿用适配器默认模式"
    );
    for kind in [
        BackendKind::Codex,
        BackendKind::Antigravity,
        BackendKind::OpenCode,
    ] {
        assert!(
            workspace_staff_session_meta(kind, None, &roots).is_none(),
            "{kind:?} 不应使用 Claude 专属 meta"
        );
    }
    let legacy = session_meta(BackendKind::ClaudeCode, None, true).expect("legacy staff");
    assert_eq!(
        legacy["claudeCode"]["options"]["tools"],
        serde_json::json!(["Bash", "Read"]),
        "旧单任务幕僚仍须维持原工具白名单不受影响"
    );
}
