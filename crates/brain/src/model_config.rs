//! 后端模型与推理强度能力目录、选择校验与生效配置解析（纯域层，零 GPUI/Storage）。

use crate::backend::{self, BackendKind, ModelChoice, Strategy};
use crate::session_store::preferences::WorkspaceModelOverride;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffortChoice {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelCapability {
    pub id: String,
    pub name: String,
    pub efforts: Vec<EffortChoice>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BackendConfigCatalog {
    pub models: Vec<ModelCapability>,
    pub default_model_id: Option<String>,
    pub effort_config_id: Option<String>,
    pub default_efforts: Vec<EffortChoice>,
    pub default_effort_id: Option<String>,
}

impl BackendConfigCatalog {
    pub fn model_choices(&self) -> Vec<ModelChoice> {
        self.models
            .iter()
            .map(|m| ModelChoice {
                id: m.id.clone(),
                name: m.name.clone(),
            })
            .collect()
    }

    pub fn efforts_for_model(&self, model_id: Option<&str>) -> &[EffortChoice] {
        if let Some(id) = model_id {
            if let Some(found) = self.models.iter().find(|m| m.id == id) {
                return &found.efforts;
            }
        }
        if let Some(default_id) = self.default_model_id.as_deref() {
            if let Some(found) = self.models.iter().find(|m| m.id == default_id) {
                return &found.efforts;
            }
        }
        &self.default_efforts
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EffectiveSource {
    WorkspaceOverride,
    GlobalSetting,
    StrategyDefault,
    CliDefault,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectiveStaffConfig {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub effort_config_id: Option<String>,
    pub model_source: EffectiveSource,
    pub effort_source: EffectiveSource,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SelectionValidationError {
    CatalogUnavailable,
    UnknownModel(String),
    EffortUnsupported,
    InvalidEffort {
        model: Option<String>,
        effort: String,
    },
}

/// 标准化用户输入的可选配置 ID：去除首尾空白，空字符串视为默认（`None`）。
pub fn normalize_option_id(raw: Option<String>) -> Option<String> {
    raw.and_then(|value| {
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

/// 从 ACP `session/new` 或 `session/set_config_option` 的回复中解析模型与强度能力目录。
/// 兼容扁平 `SessionConfigSelectOption[]` 与分组 `SessionConfigSelectGroup[]`。
pub fn parse_config_catalog(kind: BackendKind, payload: &Value) -> BackendConfigCatalog {
    let Some(options) = payload["configOptions"].as_array() else {
        return BackendConfigCatalog::default();
    };
    let model_opt = find_model_option(options);
    let effort_opt = find_effort_option(kind, options);

    let (effort_config_id, default_efforts, default_effort_id) = match effort_opt {
        Some(opt) => (
            opt["id"].as_str().map(str::to_owned),
            extract_select_entries(opt)
                .into_iter()
                .map(|(id, name)| EffortChoice { id, name })
                .collect(),
            opt["currentValue"].as_str().map(str::to_owned),
        ),
        None => (None, Vec::new(), None),
    };

    let (default_model_id, raw_models) = match model_opt {
        Some(opt) => (
            opt["currentValue"].as_str().map(str::to_owned),
            extract_select_entries(opt),
        ),
        None => (None, Vec::new()),
    };

    let models = raw_models
        .into_iter()
        .map(|(id, name)| ModelCapability {
            id,
            name,
            efforts: default_efforts.clone(),
        })
        .collect();

    BackendConfigCatalog {
        models,
        default_model_id,
        effort_config_id,
        default_efforts,
        default_effort_id,
    }
}

/// 从 `session/set_config_option` 返回的完整 `configOptions` 中解析该模型对应的强度档位。
/// 返回 `None` 表示响应不含非空 `configOptions`（例如极简 stub）；
/// 返回 `Some((effort_id_opt, efforts))` 表示响应给出了权威配置，其中 `efforts` 为空即该模型不支持调节强度。
pub fn parse_effort_from_config_response(
    kind: BackendKind,
    payload: &Value,
) -> Option<(Option<String>, Vec<EffortChoice>)> {
    let options = payload["configOptions"].as_array()?;
    if options.is_empty() {
        return None;
    }
    match find_effort_option(kind, options) {
        Some(opt) => {
            let id = opt["id"].as_str().map(str::to_owned);
            let efforts = extract_select_entries(opt)
                .into_iter()
                .map(|(id, name)| EffortChoice { id, name })
                .collect();
            Some((id, efforts))
        }
        None => Some((None, Vec::new())),
    }
}

/// Claude Code 在尚未探测到 ACP 动态目录时的已知别名兜底（不含虚构强度档位）。
pub fn claude_fallback_catalog() -> BackendConfigCatalog {
    BackendConfigCatalog {
        models: [("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")]
            .into_iter()
            .map(|(id, name)| ModelCapability {
                id: id.into(),
                name: name.into(),
                efforts: Vec::new(),
            })
            .collect(),
        default_model_id: None,
        effort_config_id: None,
        default_efforts: Vec::new(),
        default_effort_id: None,
    }
}

/// 校验用户为当前工作空间选择的 `(model, effort)` 是否在真实后端能力内。
/// `(None, None)` 始终合法，用于随时恢复默认。
pub fn validate_selection(
    kind: BackendKind,
    strategy: Strategy,
    global_main_model: Option<&str>,
    catalog: Option<&BackendConfigCatalog>,
    selection: &WorkspaceModelOverride,
) -> Result<(), SelectionValidationError> {
    if selection.is_default() {
        return Ok(());
    }
    let fallback;
    let effective_catalog = match catalog {
        Some(cat) if !cat.models.is_empty() => Some(cat),
        _ if kind == BackendKind::ClaudeCode => {
            fallback = claude_fallback_catalog();
            Some(&fallback)
        }
        _ => None,
    };
    let Some(cat) = effective_catalog else {
        return Err(SelectionValidationError::CatalogUnavailable);
    };

    if let Some(model_id) = selection.model.as_deref() {
        if !cat.models.iter().any(|m| m.id == model_id) {
            return Err(SelectionValidationError::UnknownModel(model_id.to_owned()));
        }
    }
    if let Some(effort_id) = selection.effort.as_deref() {
        let target_model = selection
            .model
            .as_deref()
            .or(global_main_model)
            .map(str::to_owned)
            .or_else(|| backend::models_for(kind, strategy).main)
            .or_else(|| cat.default_model_id.clone());
        let efforts = cat.efforts_for_model(target_model.as_deref());
        if efforts.is_empty() {
            return Err(SelectionValidationError::EffortUnsupported);
        }
        if !efforts.iter().any(|e| e.id == effort_id) {
            return Err(SelectionValidationError::InvalidEffort {
                model: target_model,
                effort: effort_id.to_owned(),
            });
        }
    }
    Ok(())
}

/// 解析本轮工作空间常驻幕僚实际下发给 ACP 的 `(model, effort, effort_config_id)`。
/// 优先级：工作空间覆写 > 全局模型设置 > 策略默认（含 ClaudeCode 策略模型与 Codex/Antigravity 策略强度）> CLI 默认。
pub fn resolve_effective_staff_config(
    kind: BackendKind,
    strategy: Strategy,
    global_main_model: Option<&str>,
    override_selection: Option<&WorkspaceModelOverride>,
    catalog: Option<&BackendConfigCatalog>,
) -> EffectiveStaffConfig {
    let ws_model = override_selection.and_then(|o| o.model.as_deref());
    let ws_effort = override_selection.and_then(|o| o.effort.as_deref());

    let (model, model_source) = if let Some(m) = ws_model {
        (Some(m.to_owned()), EffectiveSource::WorkspaceOverride)
    } else if let Some(m) = global_main_model {
        (Some(m.to_owned()), EffectiveSource::GlobalSetting)
    } else if let Some(m) = backend::models_for(kind, strategy).main {
        (Some(m), EffectiveSource::StrategyDefault)
    } else {
        (None, EffectiveSource::CliDefault)
    };

    let (effort, effort_source) = if let Some(e) = ws_effort {
        (Some(e.to_owned()), EffectiveSource::WorkspaceOverride)
    } else if let Some(strategy_effort) = backend::effort_for(kind, strategy, true) {
        let model_rejects_effort = catalog.is_some_and(|cat| {
            !cat.models.is_empty()
                && cat.effort_config_id.is_some()
                && !cat
                    .efforts_for_model(model.as_deref())
                    .iter()
                    .any(|e| e.id == strategy_effort)
        });
        if model_rejects_effort {
            (None, EffectiveSource::CliDefault)
        } else {
            (
                Some(strategy_effort.to_owned()),
                EffectiveSource::StrategyDefault,
            )
        }
    } else {
        (None, EffectiveSource::CliDefault)
    };

    let effort_config_id =
        catalog
            .and_then(|c| c.effort_config_id.clone())
            .or_else(|| match kind {
                BackendKind::Antigravity => Some("thought_level".to_owned()),
                BackendKind::Codex => Some("reasoning_effort".to_owned()),
                BackendKind::ClaudeCode | BackendKind::OpenCode => None,
            });

    EffectiveStaffConfig {
        model,
        effort,
        effort_config_id,
        model_source,
        effort_source,
    }
}

fn find_model_option(options: &[Value]) -> Option<&Value> {
    options
        .iter()
        .find(|opt| opt["category"] == "model")
        .or_else(|| options.iter().find(|opt| opt["id"] == "model"))
}

fn find_effort_option(kind: BackendKind, options: &[Value]) -> Option<&Value> {
    options
        .iter()
        .find(|opt| opt["category"] == "thought_level")
        .or_else(|| {
            let preferred_id = match kind {
                BackendKind::Antigravity => "thought_level",
                _ => "reasoning_effort",
            };
            options.iter().find(|opt| opt["id"] == preferred_id)
        })
        .or_else(|| {
            options
                .iter()
                .find(|opt| opt["id"] == "reasoning_effort" || opt["id"] == "thought_level")
        })
}

fn extract_select_entries(option: &Value) -> Vec<(String, String)> {
    let Some(items) = option["options"].as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        if let Some(group_items) = item["options"].as_array() {
            for entry in group_items {
                push_entry(&mut out, &mut seen, entry);
            }
        } else {
            push_entry(&mut out, &mut seen, item);
        }
    }
    out
}

fn push_entry(out: &mut Vec<(String, String)>, seen: &mut HashSet<String>, entry: &Value) {
    let Some(id) = entry["value"].as_str().filter(|v| !v.is_empty()) else {
        return;
    };
    if !seen.insert(id.to_owned()) {
        return;
    }
    let name = entry["name"]
        .as_str()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or(id);
    out.push((id.to_owned(), name.to_owned()));
}

#[cfg(test)]
#[path = "../tests/unit/model_config_tests.rs"]
mod tests;
