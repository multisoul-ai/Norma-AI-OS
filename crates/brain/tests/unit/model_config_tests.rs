use super::*;
use serde_json::json;

/// 场景：ACP `session/new` 返回包含分组模型列表、`category=thought_level` 强度档位及无关 `mode` 项的 `configOptions`。
/// 数据构造：Codex 风格回复，model 使用分组（Recommended / More）且含重复值，effort 使用 `reasoning_effort` + `xhigh`。
/// 执行过程：调用 `parse_config_catalog`。
/// 预期结果：
///   - 正断言：按序去重提取所有模型、记住 `default_model_id`、`effort_config_id` 与 4 档强度；
///   - 负断言：`mode` 项不混入模型或强度列表。
#[test]
fn parses_grouped_models_and_effort_options_from_acp_config_options() {
    let payload = json!({
        "sessionId": "s1",
        "configOptions": [
            {
                "id": "mode",
                "category": "mode",
                "currentValue": "read-only",
                "options": [{"value": "read-only", "name": "Read-only"}]
            },
            {
                "id": "model",
                "category": "model",
                "currentValue": "gpt-6.2-sol",
                "options": [
                    {
                        "group": "recommended",
                        "name": "Recommended",
                        "options": [
                            {"value": "gpt-6.3-astra", "name": "GPT-6.3 Astra"},
                            {"value": "gpt-6.2-sol", "name": "GPT-6.2 Sol"}
                        ]
                    },
                    {
                        "group": "more",
                        "name": "More",
                        "options": [
                            {"value": "gpt-6.2-sol", "name": "Duplicate Sol"},
                            {"value": "gpt-6-luna"}
                        ]
                    }
                ]
            },
            {
                "id": "reasoning_effort",
                "category": "thought_level",
                "currentValue": "medium",
                "options": [
                    {"value": "low", "name": "Low"},
                    {"value": "medium", "name": "Medium"},
                    {"value": "high", "name": "High"},
                    {"value": "xhigh", "name": "Extra High"}
                ]
            }
        ]
    });

    let cat = parse_config_catalog(BackendKind::Codex, &payload);
    assert_eq!(
        cat.default_model_id.as_deref(),
        Some("gpt-6.2-sol"),
        "应记录默认模型 currentValue"
    );
    assert_eq!(
        cat.effort_config_id.as_deref(),
        Some("reasoning_effort"),
        "应记录强度配置项 ID"
    );
    assert_eq!(
        cat.default_effort_id.as_deref(),
        Some("medium"),
        "应记录默认强度 currentValue"
    );
    let ids: Vec<_> = cat.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6-luna"],
        "应展开分组并按首次出现顺序去重"
    );
    assert_eq!(
        cat.models[2].name, "gpt-6-luna",
        "缺失 name 时应回退使用 value"
    );
    let effort_ids: Vec<_> = cat.default_efforts.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        effort_ids,
        vec!["low", "medium", "high", "xhigh"],
        "应完整提取所有强度档位"
    );
    assert!(!ids.contains(&"read-only"), "mode 选项不得混入模型列表");
}

/// 场景：切模型后的 `set_config_option` 返回完整 `configOptions`，不同模型可能不含强度项或返回新档位。
/// 数据构造：分别构造带 2 档 `thought_level` 的回复、仅剩 `model`（无强度）的回复，以及极简空 `configOptions` 回复。
/// 执行过程：调用 `parse_effort_from_config_response`。
/// 预期结果：有强度项返回具体档位；非空列表缺失强度项返回 `Some((None, []))`；空列表/缺字段返回 `None` 表示不可判定。
#[test]
fn parses_per_model_effort_updates_and_distinguishes_unsupported_from_stub() {
    let with_effort = json!({
        "configOptions": [
            {"id": "model", "currentValue": "gemini-4-hydrogen", "options": [{"value": "gemini-4-hydrogen", "name": "Hydrogen"}]},
            {"id": "thought_level", "category": "thought_level", "currentValue": "medium", "options": [
                {"value": "low", "name": "Low"},
                {"value": "high", "name": "High"}
            ]}
        ]
    });
    let (id, efforts) = parse_effort_from_config_response(BackendKind::Antigravity, &with_effort)
        .expect("完整响应应解析出强度项");
    assert_eq!(id.as_deref(), Some("thought_level"), "应识别 thought_level");
    assert_eq!(efforts.len(), 2, "应返回该模型支持的 2 档强度");

    let no_effort = json!({
        "configOptions": [
            {"id": "model", "currentValue": "orchestrator", "options": [{"value": "orchestrator", "name": "Orchestrator"}]}
        ]
    });
    let (id2, efforts2) = parse_effort_from_config_response(BackendKind::Antigravity, &no_effort)
        .expect("非空 configOptions 缺失强度项代表该模型不支持强度");
    assert_eq!(id2, None, "无强度项时 id 为 None");
    assert!(efforts2.is_empty(), "不支持强度的模型应返回空档位");

    assert_eq!(
        parse_effort_from_config_response(BackendKind::Codex, &json!({"configOptions": []})),
        None,
        "空 configOptions stub 不得误判为清空已有能力"
    );
    assert_eq!(
        parse_effort_from_config_response(BackendKind::Codex, &json!({})),
        None,
        "缺少 configOptions 字段不得误判为清空已有能力"
    );
}

/// 场景：验证配置校验对合法选项、默认恢复、未知模型、不支持强度和跨模型不兼容强度的精确判定。
/// 数据构造：Antigravity 目录含 `gemini-4-hydrogen`（支持 low/high）与 `orchestrator`（不支持强度）；另测 OpenCode 与 ClaudeCode。
/// 执行过程：逐一调用 `validate_selection`。
/// 预期结果：合法组合与 `(None, None)` 通过；非法模型/非法强度/不支持强度的组合分别返回明确结构化错误。
#[test]
fn validates_workspace_selection_against_real_per_model_capabilities() {
    let catalog = BackendConfigCatalog {
        models: vec![
            ModelCapability {
                id: "gemini-4-hydrogen".into(),
                name: "Hydrogen".into(),
                efforts: vec![
                    EffortChoice {
                        id: "low".into(),
                        name: "Low".into(),
                    },
                    EffortChoice {
                        id: "high".into(),
                        name: "High".into(),
                    },
                ],
            },
            ModelCapability {
                id: "orchestrator".into(),
                name: "Orchestrator".into(),
                efforts: Vec::new(),
            },
        ],
        default_model_id: Some("gemini-4-hydrogen".into()),
        effort_config_id: Some("thought_level".into()),
        default_efforts: vec![
            EffortChoice {
                id: "low".into(),
                name: "Low".into(),
            },
            EffortChoice {
                id: "high".into(),
                name: "High".into(),
            },
        ],
        default_effort_id: Some("low".into()),
    };

    assert_eq!(
        validate_selection(
            BackendKind::Antigravity,
            Strategy::Auto,
            None,
            Some(&catalog),
            &WorkspaceModelOverride::default()
        ),
        Ok(()),
        "恢复默认 (None, None) 必须始终合法"
    );
    assert_eq!(
        validate_selection(
            BackendKind::Antigravity,
            Strategy::Auto,
            None,
            Some(&catalog),
            &WorkspaceModelOverride {
                model: Some("gemini-4-hydrogen".into()),
                effort: Some("high".into()),
            }
        ),
        Ok(()),
        "支持的模型和强度组合应合法"
    );
    assert_eq!(
        validate_selection(
            BackendKind::Antigravity,
            Strategy::Auto,
            None,
            Some(&catalog),
            &WorkspaceModelOverride {
                model: Some("nonexistent".into()),
                effort: None,
            }
        ),
        Err(SelectionValidationError::UnknownModel("nonexistent".into())),
        "不存在的模型必须被拒绝"
    );
    assert_eq!(
        validate_selection(
            BackendKind::Antigravity,
            Strategy::Auto,
            None,
            Some(&catalog),
            &WorkspaceModelOverride {
                model: Some("orchestrator".into()),
                effort: Some("high".into()),
            }
        ),
        Err(SelectionValidationError::EffortUnsupported),
        "不支持强度的模型显式选强度必须返回 EffortUnsupported"
    );
    assert_eq!(
        validate_selection(
            BackendKind::Antigravity,
            Strategy::Auto,
            None,
            Some(&catalog),
            &WorkspaceModelOverride {
                model: Some("gemini-4-hydrogen".into()),
                effort: Some("xhigh".into()),
            }
        ),
        Err(SelectionValidationError::InvalidEffort {
            model: Some("gemini-4-hydrogen".into()),
            effort: "xhigh".into(),
        }),
        "模型不支持的强度档位必须返回 InvalidEffort"
    );
    assert_eq!(
        validate_selection(
            BackendKind::Codex,
            Strategy::Auto,
            None,
            None,
            &WorkspaceModelOverride {
                model: Some("gpt-6.2-sol".into()),
                effort: None,
            }
        ),
        Err(SelectionValidationError::CatalogUnavailable),
        "未探测到真实能力目录时不得放行未验证的非 Claude 模型"
    );
    assert_eq!(
        validate_selection(
            BackendKind::ClaudeCode,
            Strategy::Auto,
            None,
            None,
            &WorkspaceModelOverride {
                model: Some("sonnet".into()),
                effort: None,
            }
        ),
        Ok(()),
        "ClaudeCode 无动态目录时应使用已知别名兜底通过 sonnet"
    );
    assert_eq!(
        validate_selection(
            BackendKind::ClaudeCode,
            Strategy::Auto,
            None,
            None,
            &WorkspaceModelOverride {
                model: Some("sonnet".into()),
                effort: Some("high".into()),
            }
        ),
        Err(SelectionValidationError::EffortUnsupported),
        "ClaudeCode 兜底目录无强度档位时不得放行强度设置"
    );
}

/// 场景：验证工作空间覆写、全局设置、策略默认与恢复默认的完整解析优先级。
/// 数据构造：分别测试 ClaudeCode 恢复默认跟随 Auto/Speed 策略、Codex 工作空间覆写覆盖全局、以及 Antigravity 不支持强度的模型不硬发策略强度。
/// 执行过程：调用 `resolve_effective_staff_config`。
/// 预期结果：工作空间覆写 > 全局主模型 > 策略默认 > CLI 默认；恢复默认后严格回退策略映射。
#[test]
fn resolves_effective_config_with_workspace_override_and_strategy_fallback() {
    let claude_auto =
        resolve_effective_staff_config(BackendKind::ClaudeCode, Strategy::Auto, None, None, None);
    assert_eq!(
        claude_auto.model.as_deref(),
        Some("opus"),
        "ClaudeCode 默认/恢复默认在 Auto 策略下必须回退 opus"
    );
    assert_eq!(claude_auto.model_source, EffectiveSource::StrategyDefault);
    assert_eq!(claude_auto.effort, None, "ClaudeCode 默认不发强度");

    let claude_speed =
        resolve_effective_staff_config(BackendKind::ClaudeCode, Strategy::Speed, None, None, None);
    assert_eq!(
        claude_speed.model.as_deref(),
        Some("haiku"),
        "ClaudeCode 在 Speed 策略下必须回退 haiku"
    );

    let codex_override = resolve_effective_staff_config(
        BackendKind::Codex,
        Strategy::Speed,
        Some("gpt-6-luna"),
        Some(&WorkspaceModelOverride {
            model: Some("gpt-6.3-astra".into()),
            effort: Some("xhigh".into()),
        }),
        None,
    );
    assert_eq!(codex_override.model.as_deref(), Some("gpt-6.3-astra"));
    assert_eq!(
        codex_override.model_source,
        EffectiveSource::WorkspaceOverride
    );
    assert_eq!(codex_override.effort.as_deref(), Some("xhigh"));
    assert_eq!(
        codex_override.effort_source,
        EffectiveSource::WorkspaceOverride
    );
    assert_eq!(
        codex_override.effort_config_id.as_deref(),
        Some("reasoning_effort")
    );

    let codex_restored = resolve_effective_staff_config(
        BackendKind::Codex,
        Strategy::Quality,
        Some("gpt-6.2-sol"),
        Some(&WorkspaceModelOverride::default()),
        None,
    );
    assert_eq!(
        codex_restored.model.as_deref(),
        Some("gpt-6.2-sol"),
        "恢复默认后应沿用全局主模型"
    );
    assert_eq!(codex_restored.model_source, EffectiveSource::GlobalSetting);
    assert_eq!(
        codex_restored.effort.as_deref(),
        Some("high"),
        "恢复默认后 Codex Quality 策略强度应回到 high"
    );
    assert_eq!(
        codex_restored.effort_source,
        EffectiveSource::StrategyDefault
    );

    let agy_catalog = BackendConfigCatalog {
        models: vec![ModelCapability {
            id: "orchestrator".into(),
            name: "Orchestrator".into(),
            efforts: Vec::new(),
        }],
        default_model_id: Some("orchestrator".into()),
        effort_config_id: Some("thought_level".into()),
        default_efforts: Vec::new(),
        default_effort_id: None,
    };
    let agy_orch = resolve_effective_staff_config(
        BackendKind::Antigravity,
        Strategy::Quality,
        None,
        Some(&WorkspaceModelOverride {
            model: Some("orchestrator".into()),
            effort: None,
        }),
        Some(&agy_catalog),
    );
    assert_eq!(
        agy_orch.effort, None,
        "目录已确认模型不支持任何强度档位时，不应强行下发策略强度"
    );
    assert_eq!(agy_orch.effort_source, EffectiveSource::CliDefault);
}
