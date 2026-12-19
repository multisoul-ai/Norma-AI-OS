use super::*;
use serde_json::json;
use std::process::Command;

/// 场景：Antigravity 幕僚与主大脑会话均须使用独立 `--cli_dir_name` 隔离用户日常模式与权限，
/// 仅继承认证、自定义模型与代理字段；其他后端不改动。
///
/// 数据构造：隔离 HOME 下写入含 modelProvider/gcp/customModels/sandboxProxy 与宽松权限的用户配置。
/// 执行过程：对 Antigravity 幕僚、Antigravity 非幕僚与 OpenCode 幕僚分别调用 configure。
/// 预期结果：
///   - 正断言：幕僚用 `norma-staff` 并硬拒写文件/外网/下载/MCP、要求 command 与 read_file 走回调；
///     非幕僚用 `norma-brain` 隔离模式与 MCP、要求 command 走回调且不拒写文件；两者均保留认证/代理键
///   - 负断言：两者均不继承用户 allow/auto/always-proceed；非 Antigravity 后端不追加参数也不写文件
#[test]
fn staff_antigravity_isolates_permissions_while_preserving_auth_keys() {
    let home = tempfile::tempdir().expect("home");
    let user_dir = home.path().join(".gemini").join("antigravity-cli");
    std::fs::create_dir_all(&user_dir).expect("mkdir user dir");
    std::fs::write(
        user_dir.join("settings.json"),
        serde_json::to_string_pretty(&json!({
            "modelProvider": "gemini",
            "gcp": {"project": "demo-proj", "location": "us-central1"},
            "customModels": [{"id": "custom-1"}],
            "customModelsConfig": {"models": []},
            "useG1Credits": true,
            "sandboxProxy": {"http": "http://127.0.0.1:7890"},
            "agentMode": "auto",
            "toolPermission": "always-proceed",
            "allowNonWorkspaceAccess": true,
            "enableTerminalSandbox": true,
            "permissions": {"allow": ["command(*)", "write_file(*)"]}
        }))
        .expect("serialize"),
    )
    .expect("write user settings");

    let mut staff_cmd = Command::new("agy");
    staff_cmd.arg("acp").env("HOME", home.path());
    configure(&mut staff_cmd, BackendKind::Antigravity, true).expect("configure staff");
    let args: Vec<_> = staff_cmd
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        vec!["acp", "--cli_dir_name", STAFF_CLI_DIR_NAME],
        "Antigravity 幕僚必须附加独立 norma-staff 参数"
    );
    let staff_file = user_dir.join(STAFF_CLI_DIR_NAME).join("settings.json");
    let saved: Value =
        serde_json::from_slice(&std::fs::read(&staff_file).expect("staff settings")).expect("json");
    assert_eq!(saved["modelProvider"], "gemini", "应保留 modelProvider");
    assert_eq!(
        saved["gcp"]["project"], "demo-proj",
        "应保留用户 GCP 认证配置"
    );
    assert_eq!(
        saved["customModels"][0]["id"], "custom-1",
        "应保留 customModels"
    );
    assert_eq!(
        saved["sandboxProxy"]["http"], "http://127.0.0.1:7890",
        "应保留 sandboxProxy"
    );
    assert_eq!(saved["useG1Credits"], true, "应保留 useG1Credits");
    assert_eq!(saved["agentMode"], "", "幕僚不能继承 auto 模式");
    assert_eq!(
        saved["toolPermission"], "request-review",
        "幕僚不能继承 always-proceed"
    );
    assert_eq!(
        saved["allowNonWorkspaceAccess"], false,
        "幕僚不能继承项目外访问"
    );
    assert_eq!(
        saved["enableTerminalSandbox"], false,
        "幕僚不能走沙箱跳过命令回调"
    );
    assert_eq!(
        saved["permissions"]["allow"],
        json!([]),
        "幕僚不能继承用户的 allow 规则"
    );
    assert_eq!(
        saved["permissions"]["ask"],
        json!(["command(*)", "read_file(*)"]),
        "幕僚每次命令与读文件都须进入权限回调"
    );
    assert_eq!(
        saved["permissions"]["deny"],
        json!([
            "write_file(*)",
            "read_url(*)",
            "execute_url(*)",
            "download_url(*)",
            "mcp(*)"
        ]),
        "幕僚必须硬拒绝写文件、网络访问、下载与 MCP"
    );

    let mut main_cmd = Command::new("agy");
    main_cmd.arg("acp").env("HOME", home.path());
    configure(&mut main_cmd, BackendKind::Antigravity, false).expect("configure main");
    let main_args: Vec<_> = main_cmd
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        main_args,
        vec!["acp", "--cli_dir_name", BRAIN_CLI_DIR_NAME],
        "非幕僚 Antigravity 会话应使用独立的 norma-brain 配置目录"
    );
    let brain_file = user_dir.join(BRAIN_CLI_DIR_NAME).join("settings.json");
    let brain_saved: Value =
        serde_json::from_slice(&std::fs::read(&brain_file).expect("brain settings")).expect("json");
    assert_eq!(brain_saved["agentMode"], "", "主会话不能继承用户日常模式");
    assert_eq!(
        brain_saved["permissions"]["deny"],
        json!(["mcp(*)"]),
        "主会话不限制写文件，但禁用用户 MCP"
    );
    assert_eq!(
        brain_saved["permissions"]["ask"],
        json!(["command(*)"]),
        "主会话命令进入权限回调留 trace"
    );

    let other_home = tempfile::tempdir().expect("other home");
    let mut opencode_cmd = Command::new("opencode");
    opencode_cmd.arg("acp").env("HOME", other_home.path());
    configure(&mut opencode_cmd, BackendKind::OpenCode, true).expect("configure opencode");
    assert_eq!(
        opencode_cmd.get_args().count(),
        1,
        "非 Antigravity 后端不应附加 --cli_dir_name"
    );
    assert!(
        !other_home.path().join(".gemini").exists(),
        "非 Antigravity 后端不应创建 .gemini 目录"
    );
}

/// 场景：用户缺少 settings.json 时正常生成；损坏 JSON、空 HOME 或相对 HOME 必须报错拒绝。
///
/// 数据构造：空 HOME 目录、含非法 JSON 的 HOME、HOME="" 与 HOME="relative/home"。
/// 执行过程：分别调用 configure。
/// 预期结果：空目录成功生成；损坏 JSON 返回 InvalidData；空或相对 HOME 返回 InvalidInput。
#[test]
fn staff_antigravity_handles_missing_and_corrupt_user_settings() {
    let empty_home = tempfile::tempdir().expect("empty home");
    let mut ok_cmd = Command::new("agy");
    ok_cmd.arg("acp").env("HOME", empty_home.path());
    configure(&mut ok_cmd, BackendKind::Antigravity, true).expect("missing user settings is ok");
    assert!(
        empty_home
            .path()
            .join(".gemini/antigravity-cli")
            .join(STAFF_CLI_DIR_NAME)
            .join("settings.json")
            .is_file(),
        "缺少用户 settings.json 时仍应写出幕僚配置"
    );

    let bad_home = tempfile::tempdir().expect("bad home");
    let user_dir = bad_home.path().join(".gemini/antigravity-cli");
    std::fs::create_dir_all(&user_dir).expect("mkdir");
    std::fs::write(user_dir.join("settings.json"), "{broken").expect("write broken");
    let mut bad_cmd = Command::new("agy");
    bad_cmd.arg("acp").env("HOME", bad_home.path());
    let error = configure(&mut bad_cmd, BackendKind::Antigravity, true)
        .expect_err("corrupt user settings must fail");
    assert_eq!(
        error.kind(),
        io::ErrorKind::InvalidData,
        "损坏的用户 settings.json 应返回 InvalidData 错误"
    );

    for invalid_home in ["", "relative/home"] {
        let mut cmd = Command::new("agy");
        cmd.arg("acp").env("HOME", invalid_home);
        let err = configure(&mut cmd, BackendKind::Antigravity, true)
            .expect_err("invalid HOME must be rejected");
        assert_eq!(
            err.kind(),
            io::ErrorKind::InvalidInput,
            "无效 HOME={invalid_home:?} 应返回 InvalidInput 而非写入相对路径"
        );
    }
}
