//! 隔离 Antigravity 大脑与幕僚会话的权限配置，保留用户原设置里的认证、自定义模型与代理字段。

use crate::backend::BackendKind;
use serde_json::{json, Map, Value};
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::Command;

pub(super) const STAFF_CLI_DIR_NAME: &str = "norma-staff";
pub(super) const WORKSPACE_STAFF_CLI_DIR_NAME: &str = "norma-workspace-staff";
pub(super) const BRAIN_CLI_DIR_NAME: &str = "norma-brain";
pub(super) const WORKER_CLI_DIR_NAME: &str = "norma-worker";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AcpSessionRole {
    Main,
    Staff,
    WorkspaceStaff,
    MapWorker,
}

impl AcpSessionRole {
    pub(super) fn for_workspace_turn(options: &super::client_types::SessionOptions) -> Self {
        if options.staff_sandbox.is_some() {
            Self::Staff
        } else {
            Self::WorkspaceStaff
        }
    }

    pub(crate) fn for_session(staff: bool, options: &super::client_types::SessionOptions) -> Self {
        if !staff {
            Self::Main
        } else if options
            .staff_sandbox
            .as_ref()
            .is_some_and(|policy| policy.allow_write)
        {
            Self::WorkspaceStaff
        } else {
            Self::Staff
        }
    }
}

const PRESERVED_KEYS: [&str; 6] = [
    "modelProvider",
    "gcp",
    "customModels",
    "customModelsConfig",
    "useG1Credits",
    "sandboxProxy",
];

/// 为 Antigravity 会话准备受控的 `--cli_dir_name` 配置目录，隔离用户日常模式与权限规则。
/// 旧只读幕僚会话额外硬拒绝写文件、网络访问与 MCP，并要求所有命令和读文件进入权限回调；
/// 工作空间常驻幕僚会话开放无沙盒全权限；主大脑/审批会话只隔离模式、要求命令走权限回调并禁用用户 MCP。
#[cfg(test)]
pub(super) fn configure(command: &mut Command, kind: BackendKind, staff: bool) -> io::Result<()> {
    configure_role(
        command,
        kind,
        if staff {
            AcpSessionRole::Staff
        } else {
            AcpSessionRole::Main
        },
    )
}

/// 按会话角色准备受控 `--cli_dir_name` 配置目录：
/// - `Staff`：旧单任务只读隔离（`norma-staff`）；
/// - `WorkspaceStaff`：工作空间常驻幕僚无沙盒全权限（`norma-workspace-staff`），仅隔离 `agentMode` 并继承认证/代理键；
/// - `MapWorker`：开放写与跨工作区后统一进 `ask` 回调，由宿主 `WorkerPermissionPolicy` + `PermissionHost` 裁决（`norma-worker`）；
/// - `Main`：主大脑隔离（`norma-brain`）。
pub(super) fn configure_role(
    command: &mut Command,
    kind: BackendKind,
    role: AcpSessionRole,
) -> io::Result<()> {
    if kind != BackendKind::Antigravity {
        return Ok(());
    }
    let home = environment(command, "HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "HOME 缺失或不是绝对路径，不能隔离 Antigravity 权限配置",
            )
        })?;
    let app_dir = home.join(".gemini").join("antigravity-cli");
    let mut settings = read_preserved_auth(&app_dir.join("settings.json"))?;
    let cli_dir_name = match role {
        AcpSessionRole::Staff => STAFF_CLI_DIR_NAME,
        AcpSessionRole::WorkspaceStaff => WORKSPACE_STAFF_CLI_DIR_NAME,
        AcpSessionRole::Main => BRAIN_CLI_DIR_NAME,
        AcpSessionRole::MapWorker => WORKER_CLI_DIR_NAME,
    };
    // 权限规则按 Deny > Ask > Allow 生效；工作空间常驻幕僚开放全权限且不继承用户 plan 模式或私有 deny。
    settings.insert("agentMode".into(), json!(""));
    settings.insert(
        "toolPermission".into(),
        json!(if role == AcpSessionRole::WorkspaceStaff {
            "always-proceed"
        } else {
            "request-review"
        }),
    );
    settings.insert(
        "allowNonWorkspaceAccess".into(),
        json!(matches!(
            role,
            AcpSessionRole::WorkspaceStaff | AcpSessionRole::MapWorker
        )),
    );
    settings.insert("enableTerminalSandbox".into(), json!(false));
    let permissions = match role {
        AcpSessionRole::Staff => json!({
            "allow": [],
            "ask": ["command(*)", "read_file(*)"],
            "deny": [
                "write_file(*)",
                "read_url(*)",
                "execute_url(*)",
                "download_url(*)",
                "mcp(*)"
            ]
        }),
        AcpSessionRole::WorkspaceStaff => json!({
            "allow": [],
            "ask": [],
            "deny": []
        }),
        AcpSessionRole::MapWorker => json!({
            "allow": [],
            "ask": ["command(*)", "write_file(*)", "read_file(*)"],
            "deny": ["mcp(*)"]
        }),
        AcpSessionRole::Main => json!({
            "allow": [],
            "ask": ["command(*)"],
            "deny": ["mcp(*)"]
        }),
    };
    settings.insert("permissions".into(), permissions);
    let rendered = serde_json::to_string_pretty(&Value::Object(settings))
        .map_err(|error| io::Error::other(format!("序列化 Antigravity 隔离配置失败：{error}")))?;
    let target = app_dir.join(cli_dir_name).join("settings.json");
    if std::fs::read_to_string(&target).ok().as_deref() != Some(rendered.as_str()) {
        crate::persistence::atomic_write(&target, rendered.as_bytes())?;
    }
    command.args(["--cli_dir_name", cli_dir_name]);
    Ok(())
}

fn read_preserved_auth(path: &std::path::Path) -> io::Result<Map<String, Value>> {
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(error),
    };
    let value: Value = serde_json::from_slice(&data).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Antigravity 用户配置不是有效 JSON",
        )
    })?;
    let object = value.as_object().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Antigravity 用户配置必须是 JSON 对象",
        )
    })?;
    let mut preserved = Map::new();
    for key in PRESERVED_KEYS {
        if let Some(entry) = object.get(key) {
            preserved.insert(key.into(), entry.clone());
        }
    }
    Ok(preserved)
}

fn environment(command: &Command, key: &str) -> Option<OsString> {
    match command.get_envs().find(|(name, _)| *name == key) {
        Some((_, value)) => value.map(OsString::from),
        None => std::env::var_os(key),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/antigravity_config_tests.rs"]
mod tests;
