use super::antigravity::{
    antigravity_hook_unmanaged, antigravity_hooks_installed_at, install_antigravity_hooks,
    uninstall_antigravity_hooks,
};
use super::atomic_file;
use super::cursor::{cursor_hooks_installed_at, install_cursor_hooks, uninstall_cursor_hooks};
use super::hermes::{
    hermes_plugin_installed_at, install_hermes_plugin, is_unmanaged as hermes_dir_unmanaged,
    spawn_disable_and_remove_hermes_plugin, spawn_enable_hermes_plugin, uninstall_hermes_plugin,
};
use super::json_config::{add_command_hook, add_matched_command_hook, question_hook_install};
use super::kimi::{install_kimi_hooks, kimi_hooks_installed_at, uninstall_kimi_hooks};
use super::opencode::{install_opencode_plugin, opencode_plugin_source, uninstall_opencode_plugin};
use super::pi::{install_pi_extension, pi_extension_source, uninstall_pi_extension};
use super::zcode::{install_zcode_hooks, uninstall_zcode_hooks, zcode_hooks_installed_at};
use super::{
    build_hook_command, has_pi_marker, hook_events_for_source, hook_source_arg, AgentHookError,
    HookInstallPaths, HookSource, HookTarget, AGENT_HOOK_BINARY_NAME,
    LEGACY_AGENT_HOOK_BINARY_NAME, LEGACY_GROK_HOOK_FILE_NAME, LEGACY_OPENCODE_PLUGIN_FILE_NAME,
};
use super::{default_install_paths, resolve_agent_hook_command_path};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub fn install_agent_hooks(target: HookTarget) -> Result<PathBuf, AgentHookError> {
    if matches!(target, HookTarget::OpenCode | HookTarget::Hermes) {
        let paths = default_install_paths();
        install_hook_config(target, Path::new(AGENT_HOOK_BINARY_NAME), &paths)?;
        if target == HookTarget::Hermes {
            spawn_enable_hermes_plugin();
            return Ok(paths.hermes_plugin_dir);
        }
        return Ok(paths.opencode_plugin);
    }
    if target == HookTarget::Pi {
        let paths = default_install_paths();
        install_hook_config(target, Path::new(AGENT_HOOK_BINARY_NAME), &paths)?;
        return Ok(paths.pi_extension);
    }
    let command_path = resolve_agent_hook_command_path().ok_or_else(|| {
        AgentHookError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{AGENT_HOOK_BINARY_NAME} binary not found next to Norma OS or on PATH"),
        ))
    })?;
    let paths = default_install_paths();
    install_hook_config(target, &command_path, &paths)?;
    if matches!(target, HookTarget::Hermes | HookTarget::All) {
        spawn_enable_hermes_plugin();
    }
    Ok(command_path)
}

pub fn uninstall_agent_hooks(target: HookTarget) -> Result<(), AgentHookError> {
    let paths = default_install_paths();
    if matches!(target, HookTarget::Hermes | HookTarget::All) {
        // disable 约 3 秒，放后台线程：先 disable 再删受管目录，前台只处理其余目标。
        spawn_disable_and_remove_hermes_plugin(paths.hermes_plugin_dir.clone());
    }
    if target == HookTarget::Hermes {
        return Ok(());
    }
    // Hermes 目录交给上面的后台线程：实测目录缺失时 `hermes plugins disable` 失败且
    // 在 config.yaml 残留启用条目，所以 All 不能在这里同步删目录。
    uninstall_hook_config_except_hermes(target, &paths)
}

pub fn agent_hooks_installed(target: HookTarget, paths: &HookInstallPaths) -> bool {
    match target {
        HookTarget::Claude => agent_hooks_installed_for_source(HookSource::Claude, paths),
        HookTarget::Codex => agent_hooks_installed_for_source(HookSource::Codex, paths),
        HookTarget::Cursor => agent_hooks_installed_for_source(HookSource::Cursor, paths),
        HookTarget::Grok => agent_hooks_installed_for_source(HookSource::Grok, paths),
        HookTarget::OpenCode => agent_hooks_installed_for_source(HookSource::OpenCode, paths),
        HookTarget::InfCode => agent_hooks_installed_for_source(HookSource::InfCode, paths),
        HookTarget::Pi => agent_hooks_installed_for_source(HookSource::Pi, paths),
        HookTarget::Kimi => agent_hooks_installed_for_source(HookSource::Kimi, paths),
        HookTarget::Hermes => agent_hooks_installed_for_source(HookSource::Hermes, paths),
        HookTarget::ZCode => agent_hooks_installed_for_source(HookSource::ZCode, paths),
        HookTarget::Antigravity => agent_hooks_installed_for_source(HookSource::Antigravity, paths),
        HookTarget::All => {
            agent_hooks_installed_for_source(HookSource::Claude, paths)
                && agent_hooks_installed_for_source(HookSource::Codex, paths)
                && agent_hooks_installed_for_source(HookSource::Cursor, paths)
                && agent_hooks_installed_for_source(HookSource::Grok, paths)
                && agent_hooks_installed_for_source(HookSource::OpenCode, paths)
                && agent_hooks_installed_for_source(HookSource::InfCode, paths)
                && agent_hooks_installed_for_source(HookSource::Pi, paths)
                && agent_hooks_installed_for_source(HookSource::Kimi, paths)
                && agent_hooks_installed_for_source(HookSource::Hermes, paths)
                && agent_hooks_installed_for_source(HookSource::ZCode, paths)
                && agent_hooks_installed_for_source(HookSource::Antigravity, paths)
        }
    }
}

pub fn agent_hooks_installed_for_source(source: HookSource, paths: &HookInstallPaths) -> bool {
    agent_hooks_installed_at(config_path_for_source(source, paths), source)
}

/// 目标路径上存在非 Norma 自有的 Pi 扩展 / Hermes 插件目录时返回该路径（安装会拒绝覆盖）。
pub fn unmanaged_hook_path(source: HookSource, paths: &HookInstallPaths) -> Option<PathBuf> {
    match source {
        HookSource::Pi => fs::read_to_string(&paths.pi_extension)
            .is_ok_and(|text| !has_pi_marker(&text))
            .then(|| paths.pi_extension.clone()),
        HookSource::Hermes => hermes_dir_unmanaged(&paths.hermes_plugin_dir)
            .unwrap_or(false)
            .then(|| paths.hermes_plugin_dir.clone()),
        HookSource::Antigravity => antigravity_hook_unmanaged(&paths.antigravity_hooks)
            .unwrap_or(false)
            .then(|| paths.antigravity_hooks.clone()),
        _ => None,
    }
}

pub fn agent_hooks_installed_at(path: &Path, source: HookSource) -> bool {
    if source == HookSource::Hermes {
        return hermes_plugin_installed_at(path);
    }
    if source == HookSource::OpenCode {
        // 内容不同即视为未安装，启动 reconcile 才会把旧插件换成当前版本。
        return fs::read_to_string(path).is_ok_and(|source| source == opencode_plugin_source());
    }
    if source == HookSource::Pi {
        // 内容不同即视为未安装，启动 reconcile 才会把旧扩展升级到当前版本。
        return fs::read_to_string(path).is_ok_and(|source| source == pi_extension_source());
    }
    if source == HookSource::Kimi {
        return kimi_hooks_installed_at(path);
    }
    if source == HookSource::Cursor {
        return cursor_hooks_installed_at(path);
    }
    if source == HookSource::ZCode {
        return zcode_hooks_installed_at(path);
    }
    if source == HookSource::Antigravity {
        return antigravity_hooks_installed_at(path);
    }
    let Ok(root) = read_json_or_empty(path) else {
        return false;
    };
    // Configs from before question hooks read as stale, so the Settings toggle upgrades them.
    let question_ready = question_hook_install(source).is_none_or(|(matcher, _)| {
        root.pointer("/hooks/PreToolUse")
            .and_then(Value::as_array)
            .is_some_and(|groups| {
                groups
                    .iter()
                    .filter(|group| group.get("matcher").and_then(Value::as_str) == Some(matcher))
                    .filter_map(|group| group.get("hooks").and_then(Value::as_array))
                    .flatten()
                    .filter_map(|handler| handler.get("command").and_then(Value::as_str))
                    .any(|command| {
                        is_norma_hook_command(command, source)
                            && command.ends_with("--request-question")
                    })
            })
    });
    question_ready
        && hook_events_for_source(source)
            .iter()
            .all(|event_name| event_has_norma_hook(&root, event_name, source))
}

pub fn uninstall_hook_config(
    target: HookTarget,
    paths: &HookInstallPaths,
) -> Result<(), AgentHookError> {
    uninstall_hook_config_except_hermes(target, paths)?;
    if matches!(target, HookTarget::Hermes | HookTarget::All) {
        uninstall_hermes_plugin(paths.hermes_plugin_dir.as_path())?;
    }
    Ok(())
}

/// 卸载除 Hermes 目录插件之外的目标；Hermes 须先 disable 再删目录，由调用方排序。
pub fn uninstall_hook_config_except_hermes(
    target: HookTarget,
    paths: &HookInstallPaths,
) -> Result<(), AgentHookError> {
    remove_legacy_hook_files(paths)?;
    if matches!(target, HookTarget::Claude | HookTarget::All) {
        uninstall_for_source(paths.claude_settings.as_path(), HookSource::Claude)?;
    }
    if matches!(target, HookTarget::Codex | HookTarget::All) {
        uninstall_for_source(paths.codex_hooks.as_path(), HookSource::Codex)?;
    }
    if matches!(target, HookTarget::Cursor | HookTarget::All) {
        uninstall_cursor_hooks(paths.cursor_hooks.as_path())?;
    }
    if matches!(target, HookTarget::Grok | HookTarget::All) {
        uninstall_for_source(paths.grok_hooks.as_path(), HookSource::Grok)?;
    }
    if matches!(target, HookTarget::OpenCode | HookTarget::All) {
        uninstall_opencode_plugin(paths.opencode_plugin.as_path())?;
    }
    if matches!(target, HookTarget::InfCode | HookTarget::All) {
        uninstall_for_source(paths.infcode_settings.as_path(), HookSource::InfCode)?;
    }
    if matches!(target, HookTarget::Pi | HookTarget::All) {
        uninstall_pi_extension(paths.pi_extension.as_path())?;
    }
    if matches!(target, HookTarget::Kimi | HookTarget::All) {
        uninstall_kimi_hooks(paths.kimi_config.as_path())?;
    }
    if matches!(target, HookTarget::ZCode | HookTarget::All) {
        uninstall_zcode_hooks(paths.zcode_config.as_path())?;
    }
    if matches!(target, HookTarget::Antigravity | HookTarget::All) {
        uninstall_antigravity_hooks(paths.antigravity_hooks.as_path())?;
    }
    Ok(())
}

pub fn install_hook_config(
    target: HookTarget,
    command_path: &Path,
    paths: &HookInstallPaths,
) -> Result<(), AgentHookError> {
    remove_legacy_hook_files(paths)?;
    if matches!(target, HookTarget::Claude | HookTarget::All) {
        install_for_source(
            paths.claude_settings.as_path(),
            command_path,
            HookSource::Claude,
        )?;
    }
    if matches!(target, HookTarget::Codex | HookTarget::All) {
        install_for_source(paths.codex_hooks.as_path(), command_path, HookSource::Codex)?;
    }
    if matches!(target, HookTarget::Cursor | HookTarget::All) {
        install_cursor_hooks(paths.cursor_hooks.as_path(), command_path)?;
    }
    if matches!(target, HookTarget::Grok | HookTarget::All) {
        install_for_source(paths.grok_hooks.as_path(), command_path, HookSource::Grok)?;
    }
    if matches!(target, HookTarget::OpenCode | HookTarget::All) {
        install_opencode_plugin(paths.opencode_plugin.as_path())?;
    }
    if matches!(target, HookTarget::InfCode | HookTarget::All) {
        install_for_source(
            paths.infcode_settings.as_path(),
            command_path,
            HookSource::InfCode,
        )?;
    }
    if matches!(target, HookTarget::Pi | HookTarget::All) {
        install_pi_extension(paths.pi_extension.as_path())?;
    }
    if matches!(target, HookTarget::Kimi | HookTarget::All) {
        install_kimi_hooks(paths.kimi_config.as_path(), command_path)?;
    }
    if matches!(target, HookTarget::Hermes | HookTarget::All) {
        install_hermes_plugin(paths.hermes_plugin_dir.as_path())?;
    }
    if matches!(target, HookTarget::ZCode | HookTarget::All) {
        install_zcode_hooks(paths.zcode_config.as_path(), command_path)?;
    }
    if matches!(target, HookTarget::Antigravity | HookTarget::All) {
        install_antigravity_hooks(paths.antigravity_hooks.as_path(), command_path)?;
    }
    Ok(())
}

fn install_for_source(
    path: &Path,
    command_path: &Path,
    source: HookSource,
) -> Result<(), AgentHookError> {
    let mut root = read_json_or_empty(path)?;
    let command = build_hook_command(command_path, source);
    // 存量配置里改名前的旧命令先清掉，否则同一事件会新旧各触发一次。
    if serde_json::to_string(&root)?.contains(LEGACY_AGENT_HOOK_BINARY_NAME) {
        for event_name in hook_events_for_source(source) {
            remove_norma_hooks_for_event(&mut root, event_name, source);
        }
    }
    for event_name in hook_events_for_source(source) {
        add_command_hook(&mut root, event_name, &command, source);
    }
    if let Some((matcher, timeout)) = question_hook_install(source) {
        add_matched_command_hook(
            &mut root,
            "PreToolUse",
            &format!("{command} --request-question"),
            matcher,
            timeout,
        );
    }
    atomic_file::replace(path, serde_json::to_string_pretty(&root)?.as_bytes())?;
    Ok(())
}

fn uninstall_for_source(path: &Path, source: HookSource) -> Result<(), AgentHookError> {
    if !path.exists() {
        return Ok(());
    }
    let mut root = read_json_or_empty(path)?;
    let mut changed = false;
    for event_name in hook_events_for_source(source) {
        if remove_norma_hooks_for_event(&mut root, event_name, source) {
            changed = true;
        }
    }
    if changed {
        cleanup_empty_hooks(&mut root);
        atomic_file::replace(path, serde_json::to_string_pretty(&root)?.as_bytes())?;
    }
    Ok(())
}

fn config_path_for_source(source: HookSource, paths: &HookInstallPaths) -> &Path {
    match source {
        HookSource::Claude => paths.claude_settings.as_path(),
        HookSource::Codex => paths.codex_hooks.as_path(),
        HookSource::Cursor => paths.cursor_hooks.as_path(),
        HookSource::Grok => paths.grok_hooks.as_path(),
        HookSource::OpenCode => paths.opencode_plugin.as_path(),
        HookSource::InfCode => paths.infcode_settings.as_path(),
        HookSource::Pi => paths.pi_extension.as_path(),
        HookSource::Kimi => paths.kimi_config.as_path(),
        HookSource::Hermes => paths.hermes_plugin_dir.as_path(),
        HookSource::ZCode => paths.zcode_config.as_path(),
        HookSource::Antigravity => paths.antigravity_hooks.as_path(),
    }
}

fn event_has_norma_hook(root: &Value, event_name: &str, source: HookSource) -> bool {
    root.get("hooks")
        .and_then(|hooks| hooks.get(event_name))
        .and_then(Value::as_array)
        .is_some_and(|groups| {
            groups
                .iter()
                .any(|group| group_has_norma_hook(group, source))
        })
}

fn group_has_norma_hook(group: &Value, source: HookSource) -> bool {
    group
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|handlers| {
            handlers.iter().any(|handler| {
                handler
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|command| is_norma_hook_command(command, source))
            })
        })
}

pub(super) fn is_norma_hook_command(command: &str, source: HookSource) -> bool {
    command.contains(AGENT_HOOK_BINARY_NAME)
        && command.contains(&format!("forward --source {}", hook_source_arg(source)))
}

/// 当前或改名前旧名字的 Norma hook 命令；只用于清理，"已安装"判断仍用严格版本，
/// 这样存量用户的旧配置会被判为过期并由 reconcile 换成新名字。
pub(super) fn is_managed_hook_command(command: &str, source: HookSource) -> bool {
    is_norma_hook_command(command, source)
        || (command.contains(LEGACY_AGENT_HOOK_BINARY_NAME)
            && command.contains(&format!("forward --source {}", hook_source_arg(source))))
}

/// 清掉改名前遗留的 Grok hooks 文件条目与 OpenCode 插件文件，避免新旧同时触发。
fn remove_legacy_hook_files(paths: &HookInstallPaths) -> Result<(), AgentHookError> {
    let grok_legacy = paths.grok_hooks.with_file_name(LEGACY_GROK_HOOK_FILE_NAME);
    if grok_legacy != paths.grok_hooks {
        uninstall_for_source(&grok_legacy, HookSource::Grok)?;
    }
    let opencode_legacy = paths
        .opencode_plugin
        .with_file_name(LEGACY_OPENCODE_PLUGIN_FILE_NAME);
    if opencode_legacy != paths.opencode_plugin {
        uninstall_opencode_plugin(&opencode_legacy)?;
    }
    Ok(())
}

fn remove_norma_hooks_for_event(root: &mut Value, event_name: &str, source: HookSource) -> bool {
    ensure_object(root);
    let hooks = match root.get_mut("hooks") {
        Some(value) => value,
        None => return false,
    };
    ensure_object(hooks);
    let event_hooks = match hooks.get_mut(event_name) {
        Some(value) => value,
        None => return false,
    };
    if !event_hooks.is_array() {
        return false;
    }
    let groups = event_hooks.as_array_mut().expect("array ensured");
    let mut changed = false;
    for group in groups.iter_mut() {
        if let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) {
            let before = handlers.len();
            handlers.retain(|handler| {
                !handler
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|command| is_managed_hook_command(command, source))
            });
            if handlers.len() != before {
                changed = true;
            }
        }
    }
    let before_groups = groups.len();
    groups.retain(|group| {
        group
            .get("hooks")
            .and_then(Value::as_array)
            .is_some_and(|handlers| !handlers.is_empty())
    });
    changed || groups.len() != before_groups
}

fn cleanup_empty_hooks(root: &mut Value) {
    let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    hooks.retain(|_, event_hooks| {
        event_hooks
            .as_array()
            .is_some_and(|groups| !groups.is_empty())
    });
    if hooks.is_empty() {
        if let Some(obj) = root.as_object_mut() {
            obj.remove("hooks");
        }
    }
}

pub(super) fn read_json_or_empty(path: &Path) -> Result<Value, AgentHookError> {
    if !path.exists() {
        return Ok(json!({}));
    }
    Ok(serde_json::from_str(&fs::read_to_string(path)?)?)
}

pub(super) fn ensure_object(value: &mut Value) {
    if !value.is_object() {
        *value = json!({});
    }
}

pub(super) fn ensure_array(value: &mut Value) {
    if !value.is_array() {
        *value = json!([]);
    }
}
