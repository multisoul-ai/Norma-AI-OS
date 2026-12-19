use super::*;

/// 迁移后的确认规则在App配置往返中保持范围，旧字符串规则继续全局生效。
/// 数据：一个全局Write规则和一个alpha专属Bash规则，另读一次旧字符串配置。
/// 执行：生产解析、序列化、再次解析，再按实际workspace匹配规则。
/// 预期：alpha受项目规则约束，beta不受它影响；全局规则覆盖两者及未来项目。
#[test]
fn migrated_confirmation_rules_keep_scope_through_settings_round_trip() {
    let settings = parse_settings(
        r#"{"always_ask":[{"workspace_id":null,"key":"Write"},{"workspace_id":"alpha","key":"Bash:cargo"}]}"#,
    );
    assert_eq!(settings.always_ask.len(), 2, "不能丢掉迁移后的结构化规则");
    let saved = settings_json(&settings).unwrap();
    let reloaded = parse_settings(&saved);
    assert_eq!(reloaded, settings, "序列化后规则身份保持");
    assert!(
        reloaded
            .always_ask
            .iter()
            .any(|rule| rule.matches(Some("alpha"), "Bash:cargo")),
        "alpha原规则生效"
    );
    assert!(
        !reloaded
            .always_ask
            .iter()
            .any(|rule| rule.matches(Some("beta"), "Bash:cargo")),
        "不能扩大到beta"
    );
    assert!(
        reloaded
            .always_ask
            .iter()
            .any(|rule| rule.matches(Some("future"), "Write")),
        "全局规则覆盖未来项目"
    );
    let legacy = parse_settings(r#"{"always_ask":["Write"]}"#);
    assert!(
        legacy.always_ask[0].matches(Some("alpha"), "Write"),
        "旧字符串仍为全局规则"
    );
}

/// Codex、OpenCode 的模型按后端分别保存，写入再读回不变；Claude Code 仍用原来的两项。
///
/// 数据构造：Codex 主会话 gpt-6-astra、审批不设；OpenCode 两项都设。
/// 预期结果：
///   - 正断言：读回的 backend_models 与写入一致；旧配置（没有这一项）读出为空
///   - 负断言：Codex 的模型不会写进 Claude 的 main_model
#[test]
fn backend_models_round_trip_per_backend() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = BrainSettings::default();
    settings.backend_models.insert(
        BackendKind::Codex,
        ModelPair {
            main: Some("gpt-6-astra".into()),
            approval: None,
        },
    );
    settings.backend_models.insert(
        BackendKind::OpenCode,
        ModelPair {
            main: Some("opencode/big-pickle".into()),
            approval: Some("opencode/beam-free".into()),
        },
    );
    settings.backend_models.insert(
        BackendKind::Antigravity,
        ModelPair {
            main: Some("gemini-4-neon".into()),
            approval: Some("gemini-4-hydrogen".into()),
        },
    );
    save_settings_to(dir.path(), &settings).unwrap();
    let read = parse_settings(&std::fs::read_to_string(dir.path().join("config.json")).unwrap());
    assert_eq!(read.backend_models, settings.backend_models);
    assert_eq!(read.main_model, None, "Codex 的模型不能变成 Claude 的");
    assert!(parse_settings("{}").backend_models.is_empty());
}

/// 启动时按所选后端取模型：Claude Code 用原来的两项，其他后端用各自保存的。
///
/// 数据构造：Claude 主会话 opus；Codex 主会话 gpt-6-astra。
/// 预期结果：
///   - 正断言：选 Claude 得到 opus，选 Codex 得到 gpt-6-astra
///   - 负断言：选 OpenCode（没保存）得到空，交给 CLI 默认
#[test]
fn models_for_backend_follow_the_chosen_backend() {
    let mut settings = BrainSettings {
        main_model: Some("opus".into()),
        ..BrainSettings::default()
    };
    settings.backend_models.insert(
        BackendKind::Codex,
        ModelPair {
            main: Some("gpt-6-astra".into()),
            approval: None,
        },
    );
    assert_eq!(
        settings.models_for(BackendKind::ClaudeCode).main.as_deref(),
        Some("opus")
    );
    assert_eq!(
        settings.models_for(BackendKind::Codex).main.as_deref(),
        Some("gpt-6-astra")
    );
    assert_eq!(
        settings.models_for(BackendKind::OpenCode),
        ModelPair::default()
    );
    settings.backend_models.insert(
        BackendKind::Antigravity,
        ModelPair {
            main: Some("gemini-4-neon".into()),
            approval: Some("gemini-4-hydrogen".into()),
        },
    );
    assert_eq!(
        settings
            .models_for(BackendKind::Antigravity)
            .main
            .as_deref(),
        Some("gemini-4-neon"),
        "选 Antigravity 时应取 Antigravity 保存的主模型"
    );
    assert_eq!(
        settings
            .models_for(BackendKind::Antigravity)
            .approval
            .as_deref(),
        Some("gemini-4-hydrogen"),
        "选 Antigravity 时应取 Antigravity 保存的审批模型"
    );
}

/// nvm 版本目录按数值比较，v9 不能排在 v22 前面；非版本目录被忽略。
/// 预期结果：解析出数值元组，排序后 v22 大于 v9。
#[test]
fn node_versions_compare_numerically() {
    assert_eq!(super::node_version("v22.22.0"), Some((22, 22, 0)));
    assert_eq!(super::node_version("default"), None);
    assert!(super::node_version("v22.0.0") > super::node_version("v9.11.2"));
}

/// 含空格的 norma 路径改用状态目录下的无空格符号链接，普通路径原样返回。
/// 数据构造：临时状态目录和一个名为 `Norma OS.app` 的假可执行文件。
/// 预期结果：返回链接路径、不含空格、指向原文件；重复调用得到同一路径。
#[test]
fn spaced_norma_bin_gets_a_shell_safe_link() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("Norma OS.app");
    std::fs::write(&real, "").unwrap();
    let state = dir.path().join("state");
    let link = super::shell_safe_bin(&state, real.clone());
    assert!(!link.to_string_lossy().contains(' '));
    assert_eq!(std::fs::read_link(&link).unwrap(), real);
    assert_eq!(super::shell_safe_bin(&state, real), link);
    let plain = std::path::PathBuf::from("/bin/norma");
    assert_eq!(super::shell_safe_bin(&state, plain.clone()), plain);
}

/// 场景：切换大脑后端后，norma-brain skill 只留在当前后端，旧后端里的托管副本被卸载。
/// 数据构造：隔离 home；先给 Claude 装好，再把当前后端换成 Codex 同步一次。
/// 预期结果：返回 true；Codex 有 skill，Claude 的被删除。
#[test]
fn brain_skill_follows_the_current_backend() {
    use norma::orchestration::{ensure_brain_skill, InstallPaths, OrchestrationProvider};
    let root = tempfile::tempdir().unwrap();
    let paths = InstallPaths::for_home_and_bundle_bin(root.path(), &root.path().join("bundle"));
    let bin = std::path::Path::new("/app/norma");
    ensure_brain_skill(&paths, OrchestrationProvider::Claude, bin).unwrap();
    assert!(
        sync_brain_skill(&paths, BackendKind::Codex, bin),
        "check: sync_brain_skill(&paths, BackendKind::Codex, bin)"
    );
    let exists = |provider| paths.brain_skill_path(provider).unwrap().exists();
    assert!(
        exists(OrchestrationProvider::Codex),
        "check: exists(OrchestrationProvider::Codex)"
    );
    assert!(
        !exists(OrchestrationProvider::Claude),
        "check: !exists(OrchestrationProvider::Claude)"
    );
    assert!(
        sync_brain_skill(&paths, BackendKind::Antigravity, bin),
        "切换到 Antigravity 时应安装其 norma-brain skill"
    );
    assert!(
        exists(OrchestrationProvider::Antigravity),
        "Antigravity 的 ~/.gemini/config/skills/norma-brain/SKILL.md 必须存在"
    );
    assert!(
        !exists(OrchestrationProvider::Codex),
        "切到 Antigravity 后旧后端 Codex 的托管 skill 必须被清理"
    );
    assert!(
        sync_brain_skill(&paths, BackendKind::ClaudeCode, bin),
        "从 Antigravity 切回 ClaudeCode 时应重新安装 Claude 的 skill"
    );
    assert!(
        !exists(OrchestrationProvider::Antigravity),
        "切离 Antigravity 后其托管 norma-brain skill 必须被清理"
    );
}
