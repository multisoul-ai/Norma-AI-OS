//! 全局幕僚配置，以及后端和适配器进程的运行环境。

use brain::{Backend, BackendKind, Strategy};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// 定时摘要的间隔。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SummaryEvery {
    FiveMinutes,
    TenMinutes,
    Off,
}

impl SummaryEvery {
    pub(crate) fn duration(self) -> Option<Duration> {
        match self {
            Self::FiveMinutes => Some(Duration::from_secs(300)),
            Self::TenMinutes => Some(Duration::from_secs(600)),
            Self::Off => None,
        }
    }
}

/// 判断较慢时是否提醒用户。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SlowReminder {
    OverviewOnly,
    VoiceAfter60s,
    Off,
}

/// 大脑可以自行决定的事；没勾选的一律交给用户。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Autonomy {
    /// 批准只读、测试、构建类的命令。
    pub readonly_commands: bool,
    /// 批准在项目目录内写文件。
    pub project_writes: bool,
    /// 主会话 `BrainOp::Assign` 能否自己派活。不管幕僚。
    pub assign_followups: bool,
    /// 幕僚没点名时能否直接派活。点名不看这个开关。
    pub staff_auto_dispatch: bool,
}

/// 一个后端的主会话与审批会话模型；`None` 交给后端自己的默认值或策略。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ModelPair {
    pub main: Option<String>,
    pub approval: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BrainSettings {
    pub enabled: bool,
    pub backend: Option<BackendKind>,
    pub strategy: Strategy,
    /// Claude Code 的模型别名（opus、sonnet、haiku）；`None` 按策略。
    pub main_model: Option<String>,
    pub approval_model: Option<String>,
    pub summary: SummaryEvery,
    pub autonomy: Autonomy,
    pub slow_reminder: SlowReminder,
    /// 多个审批同时到达时并行判断。
    pub parallel_approvals: bool,
    /// 大脑的汇报是否出声；关闭后大脑照常工作，只是不说话。
    pub speak: bool,
    /// 用户点过“以后这类先问我”的操作类别，见 `log::ask_key`。
    pub always_ask: Vec<brain::preferences::AskRule>,
    /// Codex、OpenCode、Antigravity 的模型，按后端分别保存；Claude Code 用 `main_model` 与 `approval_model`。
    pub backend_models: HashMap<BackendKind, ModelPair>,
}

impl BrainSettings {
    /// 所选后端要用的模型。
    pub(crate) fn models_for(&self, kind: BackendKind) -> ModelPair {
        match kind {
            BackendKind::ClaudeCode => ModelPair {
                main: self.main_model.clone(),
                approval: self.approval_model.clone(),
            },
            other => self.backend_models.get(&other).cloned().unwrap_or_default(),
        }
    }
}

fn kind_key(kind: BackendKind) -> &'static str {
    match kind {
        BackendKind::ClaudeCode => "claude",
        BackendKind::Codex => "codex",
        BackendKind::OpenCode => "opencode",
        BackendKind::Antigravity => "antigravity",
    }
}

impl Default for BrainSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            backend: None,
            strategy: Strategy::Auto,
            main_model: None,
            approval_model: None,
            summary: SummaryEvery::FiveMinutes,
            autonomy: Autonomy {
                readonly_commands: true,
                project_writes: true,
                // 主会话默认只提议下一步。幕僚默认可以直接派没点名、非高风险的活。
                assign_followups: false,
                staff_auto_dispatch: true,
            },
            slow_reminder: SlowReminder::OverviewOnly,
            parallel_approvals: true,
            speak: true,
            always_ask: Vec::new(),
            backend_models: HashMap::new(),
        }
    }
}

/// 静默池窗口：普通成功攒这么久再交给大脑扫一遍。默认 30 秒；
/// `NORMA_BRAIN_QUIET_SECS` 可改，供真实 App 验收缩短等待，取值 1 到 600。
pub(super) fn quiet_window() -> std::time::Duration {
    parse_quiet_secs(std::env::var("NORMA_BRAIN_QUIET_SECS").ok().as_deref())
}

pub(super) fn parse_quiet_secs(value: Option<&str>) -> std::time::Duration {
    let secs = value
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|secs| (1..=600).contains(secs))
        .unwrap_or(30);
    std::time::Duration::from_secs(secs)
}

/// 默认 `~/.norma/brain`；`NORMA_BRAIN_DIR` 可整体改位置，用于隔离测试。
pub(super) fn state_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NORMA_BRAIN_DIR").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    dirs::home_dir().map(|home| home.join(".norma").join("brain"))
}

/// 仅在后台准备已验证的全局目录后读取；IO错误不能当成默认配置。
pub(super) fn load_settings_from(directory: &Path) -> std::io::Result<BrainSettings> {
    let text = std::fs::read_to_string(directory.join("config.json"))?;
    serde_json::from_str::<Value>(&text)?;
    Ok(parse_settings(&text))
}

fn model_alias(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|alias| ["opus", "sonnet", "haiku"].contains(alias))
        .map(str::to_string)
}

/// 空文本或无效 JSON 都视为关闭；缺失的字段取默认值。
pub(super) fn parse_settings(text: &str) -> BrainSettings {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return BrainSettings::default();
    };
    let default = BrainSettings::default();
    let flag = |path: &[&str], fallback: bool| {
        path.iter()
            .try_fold(&value, |v, key| v.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(fallback)
    };
    BrainSettings {
        enabled: flag(&["enabled"], false),
        backend: match value["backend"].as_str() {
            Some("claude") => Some(BackendKind::ClaudeCode),
            Some("codex") => Some(BackendKind::Codex),
            Some("opencode") => Some(BackendKind::OpenCode),
            Some("antigravity") => Some(BackendKind::Antigravity),
            _ => None,
        },
        strategy: match value["strategy"].as_str() {
            Some("speed") => Strategy::Speed,
            Some("quality") => Strategy::Quality,
            _ => Strategy::Auto,
        },
        main_model: model_alias(&value["main_model"]),
        approval_model: model_alias(&value["approval_model"]),
        summary: match value["summary"].as_str() {
            Some("10m") => SummaryEvery::TenMinutes,
            Some("off") => SummaryEvery::Off,
            _ => default.summary,
        },
        autonomy: Autonomy {
            readonly_commands: flag(&["autonomy", "readonly_commands"], true),
            project_writes: flag(&["autonomy", "project_writes"], true),
            assign_followups: flag(&["autonomy", "assign_followups"], false),
            staff_auto_dispatch: flag(&["autonomy", "staff_auto_dispatch"], true),
        },
        slow_reminder: match value["slow_reminder"].as_str() {
            Some("voice60") => SlowReminder::VoiceAfter60s,
            Some("off") => SlowReminder::Off,
            _ => default.slow_reminder,
        },
        parallel_approvals: flag(&["parallel_approvals"], true),
        speak: flag(&["speak"], true),
        always_ask: value["always_ask"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| {
                        v.as_str()
                            .map(Into::into)
                            .or_else(|| serde_json::from_value(v.clone()).ok())
                    })
                    .collect()
            })
            .unwrap_or_default(),
        backend_models: [
            BackendKind::Codex,
            BackendKind::OpenCode,
            BackendKind::Antigravity,
        ]
        .into_iter()
        .filter_map(|kind| {
            let entry = &value["backend_models"][kind_key(kind)];
            let text = |key: &str| entry[key].as_str().map(str::to_string);
            entry.is_object().then(|| {
                (
                    kind,
                    ModelPair {
                        main: text("main"),
                        approval: text("approval"),
                    },
                )
            })
        })
        .collect(),
    }
}

pub(super) fn save_settings(
    directory: &Path,
    settings: &BrainSettings,
) -> std::io::Result<Receiver<Result<(), String>>> {
    Ok(brain::persistence::shared_writer()
        .save(directory.join("config.json"), settings_json(settings)?))
}

#[cfg(test)]
pub(super) fn save_settings_to(dir: &Path, settings: &BrainSettings) -> std::io::Result<()> {
    brain::persistence::atomic_write(
        &dir.join("config.json"),
        settings_json(settings)?.as_bytes(),
    )
}

fn settings_json(settings: &BrainSettings) -> std::io::Result<String> {
    let value = json!({
        "enabled": settings.enabled,
        "backend": settings.backend.map(kind_key),
        "strategy": match settings.strategy {
            Strategy::Speed => "speed",
            Strategy::Auto => "auto",
            Strategy::Quality => "quality",
        },
        "main_model": settings.main_model,
        "approval_model": settings.approval_model,
        "summary": match settings.summary {
            SummaryEvery::FiveMinutes => "5m",
            SummaryEvery::TenMinutes => "10m",
            SummaryEvery::Off => "off",
        },
        "autonomy": {
            "readonly_commands": settings.autonomy.readonly_commands,
            "project_writes": settings.autonomy.project_writes,
            "assign_followups": settings.autonomy.assign_followups,
            "staff_auto_dispatch": settings.autonomy.staff_auto_dispatch,
        },
        "slow_reminder": match settings.slow_reminder {
            SlowReminder::OverviewOnly => "overview",
            SlowReminder::VoiceAfter60s => "voice60",
            SlowReminder::Off => "off",
        },
        "parallel_approvals": settings.parallel_approvals,
        "speak": settings.speak,
        "always_ask": settings.always_ask,
        "backend_models": settings
            .backend_models
            .iter()
            .map(|(kind, pair)| {
                (
                    kind_key(*kind).to_string(),
                    json!({"main": pair.main, "approval": pair.approval}),
                )
            })
            .collect::<serde_json::Map<_, _>>(),
    });
    Ok(serde_json::to_string_pretty(&value)?)
}

/// GUI 启动的进程 PATH 很短，适配器又是 node 脚本；nvm 的 node 排最前，其次继承的 PATH，再补 Homebrew。
pub(super) fn search_dirs() -> Vec<PathBuf> {
    let home = dirs::home_dir();
    let mut nvm: Vec<_> = home
        .iter()
        .flat_map(|home| std::fs::read_dir(home.join(".nvm").join("versions").join("node")))
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let version = node_version(&entry.file_name().to_string_lossy())?;
            let bin = entry.path().join("bin");
            // 适配器要求 node >=22；更旧的版本让位给其后的 PATH 和 Homebrew。
            (version.0 >= 22 && bin.join("node").is_file()).then_some((version, bin))
        })
        .collect();
    nvm.sort();
    nvm.reverse();
    let mut dirs: Vec<PathBuf> = nvm.into_iter().map(|(_, bin)| bin).collect();
    dirs.extend(
        std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
            .unwrap_or_default(),
    );
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs.extend(home.map(|home| home.join(".local").join("bin")));
    dirs
}

/// 按配置挑后端；没有指定时按 Claude Code、Codex、OpenCode、Antigravity CLI 的顺序取第一个。
pub(super) fn pick_backend(settings: &BrainSettings) -> Option<Backend> {
    let dir = state_dir()?.join("adapters");
    let found = brain::backend::detect(&dir, &search_dirs());
    match settings.backend {
        Some(kind) => found.into_iter().find(|backend| backend.kind == kind),
        None => found.into_iter().next(),
    }
}

pub(super) fn adapter_env(
    token: &str,
    workspace_id: &str,
    route_id: &str,
) -> Vec<(String, String)> {
    let path = std::env::join_paths(search_dirs())
        .map(|joined| joined.to_string_lossy().into_owned())
        .unwrap_or_default();
    vec![
        ("PATH".into(), path),
        (
            "NORMA_SOCKET".into(),
            norma::client::default_socket_path().display().to_string(),
        ),
        ("NORMA_BRAIN_TOKEN".into(), token.into()),
        ("NORMA_WORKSPACE_ID".into(), workspace_id.into()),
        ("NORMA_WORKSPACE_ROUTE_ID".into(), route_id.into()),
    ]
}

/// 把 norma-brain skill 只装给当前后端，并卸载其余后端里的托管副本。
/// 返回当前后端是否装好；没装好时会话改用提示词里的命令速查，不影响启动。
pub(super) fn sync_brain_skill(
    paths: &norma::orchestration::InstallPaths,
    current: BackendKind,
    norma_bin: &Path,
) -> bool {
    use norma::orchestration::{ensure_brain_skill, remove_brain_skill, OrchestrationProvider};
    let provider = |kind| match kind {
        BackendKind::ClaudeCode => OrchestrationProvider::Claude,
        BackendKind::Codex => OrchestrationProvider::Codex,
        BackendKind::OpenCode => OrchestrationProvider::OpenCode,
        BackendKind::Antigravity => OrchestrationProvider::Antigravity,
    };
    for other in [
        BackendKind::ClaudeCode,
        BackendKind::Codex,
        BackendKind::OpenCode,
        BackendKind::Antigravity,
    ] {
        if other != current {
            if let Err(error) = remove_brain_skill(paths, provider(other)) {
                tracing::warn!(%error, "移除旧后端的 norma-brain skill 失败");
            }
        }
    }
    match ensure_brain_skill(paths, provider(current), norma_bin) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(%error, "norma-brain skill 安装失败，改用提示词里的命令速查");
            false
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/brain_config_models_tests.rs"]
mod brain_config_models_tests;

/// 解析 nvm 目录名 `v22.22.0`；按数值而不是字典序比较，避免 v9 排在 v22 前面。
fn node_version(name: &str) -> Option<(u32, u32, u32)> {
    let mut parts = name.strip_prefix('v')?.split('.').map(|p| p.parse().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// 适配器路径含空格（如 `Norma OS.app`）时，Codex 会把整条命令再包一层引号，闸门无法还原；
/// 改用状态目录下无空格的符号链接作为大脑看到的 norma 路径。
pub(super) fn shell_safe_bin(state_dir: &Path, bin: PathBuf) -> PathBuf {
    let safe = |c: char| c.is_ascii_alphanumeric() || "/._-+@:".contains(c);
    if bin.to_string_lossy().chars().all(safe) {
        return bin;
    }
    let link = state_dir.join("bin").join("norma");
    let fresh = std::fs::read_link(&link).is_ok_and(|target| target == bin);
    if !fresh {
        let _ = std::fs::create_dir_all(state_dir.join("bin"));
        let _ = std::fs::remove_file(&link);
        if std::os::unix::fs::symlink(&bin, &link).is_err() {
            return bin;
        }
    }
    link
}
