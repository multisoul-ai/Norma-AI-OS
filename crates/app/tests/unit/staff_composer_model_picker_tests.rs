//! 幕僚输入栏模型与推理强度菜单纯逻辑与主题色组单元测试。

use super::appearance::{composite_opaque, derive_staff_theme};
use super::composer_model_picker::state::{
    checked_menu_index, effort_trigger_label, model_trigger_label, picker_palette,
    reconcile_effort_on_model_change, resolve_active_efforts, step_menu_highlight,
    StaffModelOption,
};
use super::*;
use crate::app::brain_host::{BackendCatalog, BrainSettings};
use brain::model_config::{BackendConfigCatalog, EffortChoice, ModelCapability};
use brain::{BackendKind, Strategy};
use gpui::{px, size, AppContext, TestAppContext};
use std::path::Path;
use ui::ThemeId;

pub(super) struct ScopedTestBrainDir {
    previous: Option<std::ffi::OsString>,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl ScopedTestBrainDir {
    pub(super) fn set(dir: &Path) -> Self {
        let guard = super::STAFF_BRAIN_DIR_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = std::env::var_os("NORMA_BRAIN_DIR");
        std::env::set_var("NORMA_BRAIN_DIR", dir);
        Self {
            previous,
            _guard: guard,
        }
    }
}

impl Drop for ScopedTestBrainDir {
    fn drop(&mut self) {
        match &self.previous {
            Some(val) => std::env::set_var("NORMA_BRAIN_DIR", val),
            None => std::env::remove_var("NORMA_BRAIN_DIR"),
        }
    }
}

pub(super) fn rich_codex_catalog() -> BackendConfigCatalog {
    let four_efforts = vec![
        EffortChoice {
            id: "low".into(),
            name: "Low".into(),
        },
        EffortChoice {
            id: "medium".into(),
            name: "Medium".into(),
        },
        EffortChoice {
            id: "high".into(),
            name: "High".into(),
        },
        EffortChoice {
            id: "xhigh".into(),
            name: "Extra High".into(),
        },
    ];
    BackendConfigCatalog {
        models: vec![
            ModelCapability {
                id: "gpt-5.4".into(),
                name: "GPT-5.4".into(),
                efforts: four_efforts.clone(),
            },
            ModelCapability {
                id: "gpt-5.4-long-preview".into(),
                name: "GPT-5.4 Ultra Extended Reasoning Preview Model With Long Descriptive Name For Multi-Line Menu Wrapping"
                    .into(),
                efforts: vec![
                    EffortChoice {
                        id: "low".into(),
                        name: "Low".into(),
                    },
                    EffortChoice {
                        id: "medium".into(),
                        name: "Medium".into(),
                    },
                ],
            },
            ModelCapability {
                id: "gpt-fast-no-effort".into(),
                name: "GPT Fast Instant".into(),
                efforts: Vec::new(),
            },
        ],
        default_model_id: Some("gpt-5.4".into()),
        effort_config_id: Some("reasoning_effort".into()),
        default_efforts: four_efforts,
        default_effort_id: Some("medium".into()),
    }
}

pub(super) fn setup_staff_composer_window<'a>(
    test: &'a mut TestAppContext,
    dir: &Path,
    catalog: BackendCatalog,
) -> (gpui::Entity<MultisoulApp>, &'a mut gpui::VisualTestContext) {
    let paths = storage::DatabasePaths::isolated_test(dir);
    let mut app_slot = None;
    let (_, cx) = test.add_window_view(|window, cx| {
        let app = cx.new(|cx| {
            MultisoulApp::new_with_pty_factory_and_database_paths(
                cx,
                Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
                paths,
            )
        });
        app_slot = Some(app.clone());
        ui::component::Root::new(app, window, cx)
    });
    let app = app_slot.expect("app initialized");
    app.update_in(cx, |app, window, cx| {
        app.screen = crate::app::AppScreen::DesktopWorkspace;
        app.staff.enabled = true;
        app.desktop_workspace.active_id = Some("ws-picker-ui".into());
        app.staff.ws.loaded_workspace_id = Some("ws-picker-ui".into());
        app.apply_brain_settings(
            BrainSettings {
                enabled: true,
                backend: Some(BackendKind::Codex),
                strategy: Strategy::Auto,
                ..BrainSettings::default()
            },
            false,
            cx,
        );
        app.set_brain_installed_for_test(vec![BackendKind::Codex]);
        app.set_brain_catalog_for_test(BackendKind::Codex, catalog);
        app.ensure_staff_inputs(window, cx);
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    (app, cx)
}

/// 场景：验证触发器与上弹菜单在浅色（3 套）及全部深色（6 套）主题下的交互态色值均清晰区分。
/// 数据构造：遍历 3 套浅色主题（PaperBlue/LinenSage/SilverViolet）与 `ThemeId::ALL` 全部 6 套深色主题。
/// 执行过程：经 `derive_staff_theme` 生成幕僚主题后调用 `picker_palette`。
/// 预期结果：触发器与菜单各状态背景两两互异、菜单表面完全不透明且高于输入框、文字/勾选/焦点均清晰可见。
#[test]
fn picker_palette_has_distinct_states_across_light_and_all_dark_themes() {
    let themes = [
        ThemeId::PaperBlue,
        ThemeId::LinenSage,
        ThemeId::SilverViolet,
        ThemeId::InkBlack,
        ThemeId::Graphite,
        ThemeId::WarmObsidian,
        ThemeId::SapphireNight,
        ThemeId::Moonstone,
        ThemeId::DeepPetrol,
    ];
    for id in themes {
        let theme = derive_staff_theme(ui::Theme::for_id(id));
        let p = picker_palette(theme);
        let trigger_rest = composite_opaque(theme.panel_high, p.trigger_rest_bg);
        let trigger_hover = composite_opaque(theme.panel_high, p.trigger_hover_bg);
        let trigger_active = composite_opaque(theme.panel_high, p.trigger_active_bg);
        let trigger_custom = composite_opaque(theme.panel_high, p.trigger_customized_bg);
        let trigger_custom_hover =
            composite_opaque(theme.panel_high, p.trigger_customized_hover_bg);
        let trigger_custom_active =
            composite_opaque(theme.panel_high, p.trigger_customized_active_bg);
        assert_ne!(
            trigger_rest, trigger_hover,
            "{id:?}: 触发器合成 hover 须异于 rest"
        );
        assert_ne!(
            trigger_hover, trigger_active,
            "{id:?}: 触发器合成 active 须异于 hover"
        );
        assert_ne!(
            trigger_rest, trigger_custom,
            "{id:?}: 定制态合成底色须异于默认态"
        );
        assert_ne!(
            trigger_custom, trigger_custom_hover,
            "{id:?}: 定制态合成 hover 须异于 rest"
        );
        assert_ne!(
            trigger_custom_hover, trigger_custom_active,
            "{id:?}: 定制态合成 active 须异于 hover"
        );
        assert_eq!(
            p.menu_surface & 0xff,
            0xff,
            "{id:?}: 上弹菜单表面必须完全不透明"
        );
        assert_ne!(
            p.menu_surface, theme.panel_high,
            "{id:?}: 菜单表面须高于输入框底色"
        );
        let item_rest = composite_opaque(p.menu_surface, p.item_rest_bg);
        let item_hover = composite_opaque(p.menu_surface, p.item_hover_bg);
        let item_pressed = composite_opaque(p.menu_surface, p.item_pressed_bg);
        let item_checked = composite_opaque(p.menu_surface, p.item_checked_bg);
        let item_checked_hover = composite_opaque(p.menu_surface, p.item_checked_hover_bg);
        let item_checked_pressed = composite_opaque(p.menu_surface, p.item_checked_pressed_bg);
        assert_ne!(
            item_rest, item_hover,
            "{id:?}: 菜单项合成 hover 须异于 rest"
        );
        assert_ne!(
            item_hover, item_pressed,
            "{id:?}: 菜单项合成 pressed 须异于 hover"
        );
        assert_ne!(
            item_checked, item_rest,
            "{id:?}: 已勾选态合成底色须异于普通态"
        );
        assert_ne!(
            item_checked, item_hover,
            "{id:?}: 已勾选态合成底色须异于浏览态"
        );
        assert_ne!(
            item_checked, item_checked_hover,
            "{id:?}: 已勾选态悬停仍须有反馈"
        );
        assert_ne!(
            item_checked_hover, item_checked_pressed,
            "{id:?}: 已勾选态按下须比悬停更深"
        );
        assert_ne!(p.item_fg, p.menu_surface, "{id:?}: 菜单文字须清晰可见");
        assert_ne!(
            p.item_muted_fg, p.menu_surface,
            "{id:?}: 辅助文字须清晰可见"
        );
        assert_ne!(p.item_check_fg, p.menu_surface, "{id:?}: 勾选色须清晰可见");
        assert_ne!(p.focus_ring, p.menu_surface, "{id:?}: 焦点框须清晰可见");
    }
}

/// 场景：验证模型-强度联动、标签回退、勾选索引与循环键盘高亮逻辑。
/// 数据构造：3 个模型（A 含 4 档、B 含 2 档、C 不支持强度 0 档）与空目录。
/// 执行过程：分别调用 `resolve_active_efforts`、`reconcile_effort_on_model_change`、`checked_menu_index` 与 `step_menu_highlight`。
/// 预期结果：不兼容档位复位为 None、兼容档位保留、无强度或未知模型返回空，上下步进正确回绕。
#[test]
fn model_effort_resolution_reconciliation_and_highlight_stepping() {
    let options: Vec<StaffModelOption> = vec![
        (
            "m-a".into(),
            "Model A".into(),
            vec![
                ("low".into(), "低".into()),
                ("medium".into(), "中".into()),
                ("high".into(), "高".into()),
                ("xhigh".into(), "极高".into()),
            ],
        ),
        (
            "m-b".into(),
            "Model B".into(),
            vec![("low".into(), "低".into()), ("medium".into(), "中".into())],
        ),
        ("m-c".into(), "Model C".into(), Vec::new()),
    ];

    assert_eq!(
        resolve_active_efforts(&options, None).len(),
        4,
        "默认模型应沿用首项强度列表"
    );
    assert_eq!(
        resolve_active_efforts(&options, Some("m-b")).len(),
        2,
        "B 应有 2 档强度"
    );
    assert!(
        resolve_active_efforts(&options, Some("m-c")).is_empty(),
        "不支持强度的模型返回空"
    );
    assert!(
        resolve_active_efforts(&options, Some("unknown")).is_empty(),
        "未知模型返回空"
    );
    assert!(resolve_active_efforts(&[], None).is_empty(), "空目录返回空");

    assert_eq!(
        reconcile_effort_on_model_change(&options, Some("m-b"), Some("xhigh")),
        None,
        "新模型不含旧档位 xhigh 时必须回到默认"
    );
    assert_eq!(
        reconcile_effort_on_model_change(&options, Some("m-b"), Some("medium")),
        Some("medium".into()),
        "新模型兼容旧档位 medium 时应保留"
    );
    assert_eq!(
        reconcile_effort_on_model_change(&options, Some("m-c"), Some("medium")),
        None,
        "切到不支持强度的模型必须清空强度"
    );
    assert_eq!(
        reconcile_effort_on_model_change(&options, None, Some("low")),
        Some("low".into()),
        "切回默认模型且兼容 low 时保留 low"
    );

    assert_eq!(
        model_trigger_label(&options, None, "默认模型"),
        "默认模型",
        "默认文案"
    );
    assert_eq!(
        model_trigger_label(&options, Some("m-b"), "默认模型"),
        "Model B",
        "目录名称"
    );
    assert_eq!(
        model_trigger_label(&options, Some("custom-id"), "默认模型"),
        "custom-id",
        "回退 id"
    );
    assert_eq!(
        effort_trigger_label(&options[1].2, None, "默认强度"),
        "默认强度",
        "默认强度"
    );
    assert_eq!(
        effort_trigger_label(&options[1].2, Some("low"), "默认强度"),
        "低",
        "匹配强度名"
    );

    let pairs: Vec<(String, String)> = options
        .iter()
        .map(|(id, n, _)| (id.clone(), n.clone()))
        .collect();
    assert_eq!(checked_menu_index(&pairs, None), 0, "默认选中索引固定为 0");
    assert_eq!(
        checked_menu_index(&pairs, Some("m-b")),
        2,
        "第 2 个模型对应索引 2"
    );
    assert_eq!(step_menu_highlight(None, 0, 1), None, "空菜单步进返回 None");
    assert_eq!(step_menu_highlight(None, 4, 1), Some(0), "首次向下选中首项");
    assert_eq!(
        step_menu_highlight(None, 4, -1),
        Some(3),
        "首次向上选中末项"
    );
    assert_eq!(
        step_menu_highlight(Some(3), 4, 1),
        Some(0),
        "末项向下回绕首项"
    );
    assert_eq!(
        step_menu_highlight(Some(0), 4, -1),
        Some(3),
        "首项向上回绕末项"
    );
}
