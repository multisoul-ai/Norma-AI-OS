use crate::agent_hook::{grok_config_root_for, HookInstallPaths, HookSource, HookTarget};
use crate::protocol::AgentProfile;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum OrchestrationProvider {
    Claude,
    Codex,
    Cursor,
    OpenCode,
    InfCode,
    Grok,
    Kimi,
    ZCode,
    Pi,
    Hermes,
    Antigravity,
}

impl OrchestrationProvider {
    pub const ALL: [Self; 11] = [
        Self::Codex,
        Self::Claude,
        Self::Cursor,
        Self::OpenCode,
        Self::InfCode,
        Self::Grok,
        Self::Kimi,
        Self::ZCode,
        Self::Pi,
        Self::Hermes,
        Self::Antigravity,
    ];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::OpenCode => "opencode",
            Self::InfCode => "infcode",
            Self::Grok => "grok",
            Self::Kimi => "kimi",
            Self::ZCode => "zcode",
            Self::Pi => "pi",
            Self::Hermes => "hermes",
            Self::Antigravity => "antigravity",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor Agent CLI",
            Self::OpenCode => "OpenCode",
            Self::InfCode => "InfCode",
            Self::Grok => "Grok Build",
            Self::Kimi => "Kimi Code",
            Self::ZCode => "ZCode",
            Self::Pi => "Pi",
            Self::Hermes => "Hermes Agent",
            Self::Antigravity => "Antigravity CLI",
        }
    }

    /// 委派链路（模型按 skill 调用 norma 命令行）尚未用真实模型验证的 provider。
    ///
    /// hooks 与 skill 文件照常安装，但 UI 必须标注为实验性，不能暗示委派已验证。
    pub const fn delegation_unverified(self) -> bool {
        matches!(
            self,
            Self::Grok
                | Self::InfCode
                | Self::Kimi
                | Self::ZCode
                | Self::Pi
                | Self::Hermes
                | Self::Antigravity
        )
    }

    pub const fn profile(self) -> AgentProfile {
        match self {
            Self::Claude => AgentProfile::Claude,
            Self::Codex => AgentProfile::Codex,
            Self::Cursor => AgentProfile::Cursor,
            Self::OpenCode => AgentProfile::OpenCode,
            Self::InfCode => AgentProfile::InfCode,
            Self::Grok => AgentProfile::Grok,
            Self::Kimi => AgentProfile::Kimi,
            Self::ZCode => AgentProfile::ZCode,
            Self::Pi => AgentProfile::Pi,
            Self::Hermes => AgentProfile::Hermes,
            Self::Antigravity => AgentProfile::Antigravity,
        }
    }

    pub(crate) const fn hook_source(self) -> Option<HookSource> {
        match self {
            Self::Claude => Some(HookSource::Claude),
            Self::Codex => Some(HookSource::Codex),
            Self::Cursor => Some(HookSource::Cursor),
            Self::OpenCode => Some(HookSource::OpenCode),
            Self::InfCode => Some(HookSource::InfCode),
            Self::Pi => Some(HookSource::Pi),
            Self::Kimi => Some(HookSource::Kimi),
            Self::ZCode => Some(HookSource::ZCode),
            Self::Hermes => Some(HookSource::Hermes),
            Self::Antigravity => Some(HookSource::Antigravity),
            Self::Grok => Some(HookSource::Grok),
        }
    }

    pub(crate) const fn hook_target(self) -> Option<HookTarget> {
        match self {
            Self::Claude => Some(HookTarget::Claude),
            Self::Codex => Some(HookTarget::Codex),
            Self::Cursor => Some(HookTarget::Cursor),
            Self::OpenCode => Some(HookTarget::OpenCode),
            Self::InfCode => Some(HookTarget::InfCode),
            Self::Pi => Some(HookTarget::Pi),
            Self::Kimi => Some(HookTarget::Kimi),
            Self::ZCode => Some(HookTarget::ZCode),
            Self::Hermes => Some(HookTarget::Hermes),
            Self::Antigravity => Some(HookTarget::Antigravity),
            Self::Grok => Some(HookTarget::Grok),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ComponentState {
    Missing,
    Installing,
    Ready {
        version: String,
    },
    Outdated {
        installed_version: String,
        required_version: String,
    },
    Conflict {
        path: PathBuf,
        reason: String,
    },
    Failed {
        error_code: String,
        message: String,
    },
    Unsupported {
        reason: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AggregateStatus {
    NotInstalled,
    Installing,
    Ready,
    NeedsRepair,
    InstallFailed,
    Uninstalling,
    Unsupported,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderIntegration {
    pub provider: OrchestrationProvider,
    pub aggregate_status: AggregateStatus,
    pub skill_component: ComponentState,
    pub cli_component: ComponentState,
    pub hook_component: ComponentState,
    pub authorization_component: ComponentState,
    pub installed_version: Option<String>,
    pub last_error: Option<String>,
}

impl ProviderIntegration {
    pub fn from_components(
        provider: OrchestrationProvider,
        skill_component: ComponentState,
        cli_component: ComponentState,
        hook_component: ComponentState,
        authorization_component: ComponentState,
    ) -> Self {
        let components = [
            &skill_component,
            &cli_component,
            &hook_component,
            &authorization_component,
        ];
        let aggregate_status = aggregate_status(&components);
        let installed_version = components.iter().find_map(|component| match component {
            ComponentState::Ready { version } => Some(version.clone()),
            _ => None,
        });
        let last_error = components.iter().find_map(|component| match component {
            ComponentState::Conflict { reason, .. } => Some(reason.clone()),
            ComponentState::Failed { message, .. } => Some(message.clone()),
            ComponentState::Unsupported { reason } => Some(reason.clone()),
            _ => None,
        });
        Self {
            provider,
            aggregate_status,
            skill_component,
            cli_component,
            hook_component,
            authorization_component,
            installed_version,
            last_error,
        }
    }
}

/// 各 CLI 官方支持的配置根覆盖环境变量取值（空字符串视同未设置）。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CliHomeOverrides {
    pub grok_home: Option<std::ffi::OsString>,
    pub kimi_code_home: Option<std::ffi::OsString>,
    pub pi_coding_agent_dir: Option<std::ffi::OsString>,
    pub hermes_home: Option<std::ffi::OsString>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallPaths {
    pub managed_root: PathBuf,
    pub bundled_cli: PathBuf,
    pub bundled_hook: PathBuf,
    pub hook_paths: HookInstallPaths,
    pub claude_skill: PathBuf,
    pub codex_skill: PathBuf,
    pub cursor_rule: PathBuf,
    pub opencode_skill: PathBuf,
    pub infcode_skill: PathBuf,
}

impl InstallPaths {
    pub fn for_home_and_bundle_bin(home: &std::path::Path, bundle_bin: &std::path::Path) -> Self {
        Self::for_home_bundle_bin_and_env(
            home,
            bundle_bin,
            &CliHomeOverrides {
                grok_home: std::env::var_os("GROK_HOME"),
                kimi_code_home: std::env::var_os("KIMI_CODE_HOME"),
                pi_coding_agent_dir: std::env::var_os("PI_CODING_AGENT_DIR"),
                hermes_home: std::env::var_os("HERMES_HOME"),
            },
        )
    }

    /// 与 [`Self::for_home_and_bundle_bin`] 相同，但各 CLI 的目录覆盖变量由调用方显式给出，便于隔离测试。
    pub fn for_home_bundle_bin_and_env(
        home: &std::path::Path,
        bundle_bin: &std::path::Path,
        overrides: &CliHomeOverrides,
    ) -> Self {
        let non_empty = |value: &Option<std::ffi::OsString>| {
            value
                .clone()
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let pi_agent_dir = non_empty(&overrides.pi_coding_agent_dir)
            .unwrap_or_else(|| home.join(".pi").join("agent"));
        let hermes_home = non_empty(&overrides.hermes_home).unwrap_or_else(|| home.join(".hermes"));
        Self {
            managed_root: home.join("Library/Application Support/Norma OS"),
            bundled_cli: bundle_bin.join("norma"),
            bundled_hook: bundle_bin.join("norma-hook"),
            hook_paths: HookInstallPaths {
                claude_settings: home.join(".claude/settings.json"),
                codex_hooks: home.join(".codex/hooks.json"),
                cursor_hooks: home.join(".cursor/hooks.json"),
                grok_hooks: grok_config_root_for(home, overrides.grok_home.clone())
                    .join("hooks/norma-hook.json"),
                opencode_plugin: home.join(".config/opencode/plugins/norma-hook.js"),
                infcode_settings: home.join(".infcode/settings.json"),
                pi_extension: pi_agent_dir
                    .join("extensions")
                    .join(crate::agent_hook::PI_EXTENSION_FILE_NAME),
                kimi_config: crate::agent_hook::kimi_config_path_for(
                    home,
                    overrides.kimi_code_home.clone(),
                ),
                hermes_plugin_dir: hermes_home
                    .join("plugins")
                    .join(crate::agent_hook::HERMES_PLUGIN_NAME),
                zcode_config: home.join(".zcode/cli/config.json"),
                antigravity_hooks: home.join(".gemini/config/hooks.json"),
            },
            claude_skill: home.join(".claude/skills/norma-orchestration/SKILL.md"),
            codex_skill: home.join(".codex/skills/norma-orchestration/SKILL.md"),
            cursor_rule: home.join(".cursor/rules/norma-orchestration.mdc"),
            opencode_skill: home.join(".config/opencode/skills/norma-orchestration/SKILL.md"),
            infcode_skill: home.join(".infcode/skills/norma-orchestration/SKILL.md"),
        }
    }

    pub fn for_current_process() -> Result<Self, std::io::Error> {
        let home = dirs::home_dir().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "user home directory not found",
            )
        })?;
        let executable = std::env::current_exe()?;
        let bundle_bin = executable.parent().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "current executable has no parent directory",
            )
        })?;
        Ok(Self::for_home_and_bundle_bin(&home, bundle_bin))
    }

    pub fn managed_cli_path(&self) -> PathBuf {
        self.managed_root.join("bin").join("norma")
    }

    pub fn managed_hook_path(&self) -> PathBuf {
        self.managed_root.join("bin").join("norma-hook")
    }

    pub fn credential_path(&self, provider: OrchestrationProvider) -> PathBuf {
        self.managed_root
            .join("orchestration")
            .join(format!("{}.json", provider.slug()))
    }

    /// CLI 的 `skills/` 根目录，由各自已验证的 hook 路径推导，保证技能与 hook 位于同一配置根。
    ///
    /// - Kimi：`config.toml` 的父目录（`$KIMI_CODE_HOME` 或 `~/.kimi-code`）。
    /// - ZCode：`~/.zcode/cli/config.json` 上两级，即 `~/.zcode`。
    /// - Pi：`<agent_dir>/extensions/<file>` 上两级，即 `$PI_CODING_AGENT_DIR` 或 `~/.pi/agent`。
    /// - Hermes：`<HERMES_HOME>/plugins/<name>` 上两级，即 `$HERMES_HOME` 或 `~/.hermes`。
    /// - Antigravity：`hooks.json` 的父目录，即 `~/.gemini/config`。
    /// - Grok：`<grok_home>/hooks/norma-hook.json` 上两级，即 `$GROK_HOME` 或 `~/.grok`。
    fn derived_skills_root(&self, provider: OrchestrationProvider) -> Option<PathBuf> {
        let base = match provider {
            OrchestrationProvider::Grok => self.hook_paths.grok_hooks.parent()?.parent()?,
            OrchestrationProvider::Kimi => self.hook_paths.kimi_config.parent()?,
            OrchestrationProvider::ZCode => self.hook_paths.zcode_config.parent()?.parent()?,
            OrchestrationProvider::Pi => self.hook_paths.pi_extension.parent()?.parent()?,
            OrchestrationProvider::Hermes => {
                self.hook_paths.hermes_plugin_dir.parent()?.parent()?
            }
            // agy 全局配置根是 hooks.json 的父目录 ~/.gemini/config，技能在其 skills/ 下。
            OrchestrationProvider::Antigravity => self.hook_paths.antigravity_hooks.parent()?,
            _ => return None,
        };
        Some(base.join("skills"))
    }

    pub fn skill_path(&self, provider: OrchestrationProvider) -> Option<PathBuf> {
        match provider {
            OrchestrationProvider::Claude => Some(self.claude_skill.clone()),
            OrchestrationProvider::Codex => Some(self.codex_skill.clone()),
            OrchestrationProvider::Cursor => Some(self.cursor_rule.clone()),
            OrchestrationProvider::OpenCode => Some(self.opencode_skill.clone()),
            OrchestrationProvider::InfCode => Some(self.infcode_skill.clone()),
            OrchestrationProvider::Grok
            | OrchestrationProvider::Kimi
            | OrchestrationProvider::ZCode
            | OrchestrationProvider::Pi
            | OrchestrationProvider::Hermes
            | OrchestrationProvider::Antigravity => Some(
                self.derived_skills_root(provider)?
                    .join("norma-orchestration")
                    .join("SKILL.md"),
            ),
        }
    }

    fn sibling_skill_path(&self, provider: OrchestrationProvider, name: &str) -> Option<PathBuf> {
        let skills_root = match provider {
            OrchestrationProvider::Claude => self.claude_skill.parent()?.parent()?.to_path_buf(),
            OrchestrationProvider::Codex => self.codex_skill.parent()?.parent()?.to_path_buf(),
            OrchestrationProvider::OpenCode => {
                self.opencode_skill.parent()?.parent()?.to_path_buf()
            }
            OrchestrationProvider::InfCode => self.infcode_skill.parent()?.parent()?.to_path_buf(),
            OrchestrationProvider::Grok
            | OrchestrationProvider::Kimi
            | OrchestrationProvider::ZCode
            | OrchestrationProvider::Pi
            | OrchestrationProvider::Hermes
            | OrchestrationProvider::Antigravity => self.derived_skills_root(provider)?,
            OrchestrationProvider::Cursor => return None,
        };
        Some(skills_root.join(name).join("SKILL.md"))
    }

    pub fn presentation_skill_path(&self, provider: OrchestrationProvider) -> Option<PathBuf> {
        match provider {
            OrchestrationProvider::Cursor => self
                .cursor_rule
                .parent()
                .map(|dir| dir.join("norma-presentation.mdc")),
            _ => self.sibling_skill_path(provider, "norma-presentation"),
        }
    }

    /// Path of the managed `norma-brain` skill. Cursor has no skills directory, so it has none.
    pub fn brain_skill_path(&self, provider: OrchestrationProvider) -> Option<PathBuf> {
        self.sibling_skill_path(provider, "norma-brain")
    }

    /// Path of the managed `/ask-norma` entry-point skill for a Provider.
    ///
    /// ask-norma is the friendly, higher-recall entry into the Norma OS Agent delegation flow
    /// documented by `norma-orchestration`. It is derived from the orchestration skill path so it
    /// stays beside it without adding fields to `InstallPaths`.
    pub fn ask_norma_skill_path(&self, provider: OrchestrationProvider) -> Option<PathBuf> {
        match provider {
            OrchestrationProvider::Cursor => self
                .cursor_rule
                .parent()
                .map(|dir| dir.join("ask-norma.mdc")),
            _ => self.sibling_skill_path(provider, "ask-norma"),
        }
    }
}

fn aggregate_status(components: &[&ComponentState]) -> AggregateStatus {
    if components
        .iter()
        .all(|component| matches!(component, ComponentState::Unsupported { .. }))
    {
        return AggregateStatus::Unsupported;
    }
    if components
        .iter()
        .all(|component| matches!(component, ComponentState::Ready { .. }))
    {
        return AggregateStatus::Ready;
    }
    if components
        .iter()
        .all(|component| matches!(component, ComponentState::Missing))
    {
        return AggregateStatus::NotInstalled;
    }
    if components
        .iter()
        .any(|component| matches!(component, ComponentState::Installing))
    {
        return AggregateStatus::Installing;
    }
    if components
        .iter()
        .any(|component| matches!(component, ComponentState::Failed { .. }))
    {
        return AggregateStatus::InstallFailed;
    }
    AggregateStatus::NeedsRepair
}
