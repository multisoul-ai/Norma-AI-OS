//! 幕僚模型/强度非法配置校验与读写盘失败回滚单元测试。

use super::tests::{codex_catalog, enabled_codex_settings, test_app, ScopedBrainDir};
use crate::app::brain_host::BackendCatalog;
use brain::session_store::WorkspaceSessionStore;
use brain::BackendKind;
use gpui::TestAppContext;

/// 场景：非法模型、不支持强度、目录失败、写盘失败与读盘损坏时都必须显式报错且保护已有有效配置。
/// 数据构造：Codex 目录 + 无效组合；随后将偏好文件路径占位为目录触发保存 IO 失败；最后传入损坏读盘结果。
/// 预期结果：每次非法或失败调用均设置明确国际化 `self.staff.error`，且已保存的有效选择不被破坏（写失败自动回滚）。
#[test]
fn invalid_options_and_persistence_failures_surface_explicit_errors_without_corrupting_state() {
    let dir = tempfile::tempdir().expect("tempdir");
    let brain_dir = dir.path().join("brain");
    let _env = ScopedBrainDir::set(&brain_dir);

    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| test_app(dir.path(), cx));

    host.update(cx, |app, cx| {
        app.desktop_workspace.active_id = Some("ws-err".into());
        app.apply_brain_settings(enabled_codex_settings(), false, cx);
        app.set_brain_installed_for_test(vec![BackendKind::Codex]);
        app.set_brain_catalog_for_test(
            BackendKind::Codex,
            BackendCatalog::Failed("probe timeout".into()),
        );

        // 目录探测失败时，非默认选择必须显式报错，但恢复默认必须放行
        assert!(
            app.staff_model_options(cx).is_empty(),
            "探测失败时不得返回虚构模型列表"
        );
        app.set_staff_model_selection(Some("gpt-6.3-astra".into()), None, cx);
        assert_eq!(
            app.staff.error,
            Some(ui::i18n::message(
                "staff.model.catalog_failed",
                &[("reason", "probe timeout".into())]
            )),
            "能力目录失败时应显式提示失败原因"
        );
        app.set_staff_model_selection(None, None, cx);
        assert!(
            app.staff.error.is_none(),
            "即使能力目录失败，恢复默认 (None, None) 也必须成功"
        );

        // 载入真实目录后校验未知模型、不支持强度、跨模型不兼容强度
        app.set_brain_catalog_for_test(BackendKind::Codex, BackendCatalog::Ready(codex_catalog()));
        app.set_staff_model_selection(Some("gpt-6-luna".into()), Some("low".into()), cx);
        assert!(app.staff.error.is_none());

        app.set_staff_model_selection(Some("no-such-model".into()), None, cx);
        assert_eq!(
            app.staff.error,
            Some(ui::i18n::message(
                "staff.model.invalid_model",
                &[("model", "no-such-model".into())]
            )),
            "未知模型必须显式报错"
        );
        assert_eq!(
            app.staff_model_selection(cx),
            (Some("gpt-6-luna".into()), Some("low".into())),
            "非法模型不得破坏先前有效选择"
        );

        app.set_staff_model_selection(Some("fixed-no-effort".into()), Some("low".into()), cx);
        assert_eq!(
            app.staff.error,
            Some(ui::i18n::message("staff.model.effort_unsupported", &[])),
            "不支持强度的模型必须显式报错"
        );

        app.set_staff_model_selection(Some("gpt-6-luna".into()), Some("xhigh".into()), cx);
        assert_eq!(
            app.staff.error,
            Some(ui::i18n::message(
                "staff.model.invalid_effort",
                &[("effort", "xhigh".into())]
            )),
            "超出该模型支持范围的强度档位必须显式报错"
        );
        assert_eq!(
            app.staff_model_selection(cx),
            (Some("gpt-6-luna".into()), Some("low".into())),
            "非法强度不得破坏先前有效选择"
        );

        // 模拟读盘损坏显式提示
        app.apply_loaded_workspace_model_preferences(Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "corrupt json",
        )));
        assert_eq!(
            app.staff.error,
            Some(ui::i18n::message(
                "staff.model.load_failed",
                &[("reason", "corrupt json".into())]
            )),
            "偏好文件损坏必须显式报错"
        );
    });
    cx.run_until_parked();

    // 模拟写盘失败自动回滚：将偏好目标路径替换成非空目录，使 atomic_write 替换失败
    let store = WorkspaceSessionStore::new(brain_dir.clone());
    let prefs_path = store.preferences_path("ws-err");
    let _ = std::fs::remove_file(&prefs_path);
    std::fs::create_dir_all(prefs_path.join("blocker")).expect("create blocking dir");

    host.update(cx, |app, cx| {
        app.set_staff_model_selection(Some("gpt-6.3-astra".into()), Some("high".into()), cx);
    });
    cx.run_until_parked();

    host.update(cx, |app, cx| {
        assert_eq!(
            app.staff_model_selection(cx),
            (Some("gpt-6-luna".into()), Some("low".into())),
            "落盘失败后内存选择必须回滚到上一次已保存的有效值"
        );
        assert!(app.staff.error.is_some(), "落盘失败必须显式展示错误提示");
    });
}

/// 场景：验证初始读盘迟到时不会复活用户刚恢复默认 `(None, None)` 的后端配置，且跨工作空间快速切换仍能按序落盘前一个工作空间的最新选择。
/// 数据构造：隔离目录 + Codex 目录；先模拟用户在 ws-race 恢复默认后再注入含旧 Codex 与 Claude 偏好的迟到读盘结果；再模拟 ws-a 连选 M1/M2 后立即切去 ws-b。
/// 预期结果：迟到读盘跳过已改动的 Codex（不复活旧值）但合入未改动的 Claude；切去 ws-b 后，ws-a 磁盘最终落盘 M2 不丢失。
#[test]
fn late_load_does_not_resurrect_default_and_workspace_switch_drains_queued_saves() {
    let dir = tempfile::tempdir().expect("tempdir");
    let brain_dir = dir.path().join("brain");
    let _env = ScopedBrainDir::set(&brain_dir);

    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| test_app(dir.path(), cx));

    host.update(cx, |app, cx| {
        app.desktop_workspace.active_id = Some("ws-race".into());
        app.staff.ws.loaded_workspace_id = Some("ws-race".into());
        app.apply_brain_settings(enabled_codex_settings(), false, cx);
        app.set_brain_installed_for_test(vec![BackendKind::Codex]);
        app.set_brain_catalog_for_test(BackendKind::Codex, BackendCatalog::Ready(codex_catalog()));

        // 用户在初始读盘到达前主动恢复 Codex 默认
        app.set_staff_model_selection(None, None, cx);
        let mut late_disk = brain::session_store::preferences::WorkspaceStaffPreferences::default();
        late_disk.set_for_backend(
            BackendKind::Codex,
            brain::session_store::preferences::WorkspaceModelOverride {
                model: Some("gpt-6.3-astra".into()),
                effort: Some("high".into()),
            },
            10,
        );
        late_disk.set_for_backend(
            BackendKind::ClaudeCode,
            brain::session_store::preferences::WorkspaceModelOverride {
                model: Some("sonnet".into()),
                effort: None,
            },
            10,
        );
        app.apply_loaded_workspace_model_preferences(Ok(late_disk));

        assert_eq!(
            app.staff_model_selection(cx),
            (None, None),
            "迟到读盘不得复活用户刚恢复默认的 Codex 配置"
        );
        assert_eq!(
            app.staff
                .ws
                .model_preferences
                .for_backend(BackendKind::ClaudeCode)
                .model
                .as_deref(),
            Some("sonnet"),
            "未改动过的其他后端偏好仍须正确合入"
        );

        // 在 ws-a 连续修改两次后立即切去 ws-b，确保排队中的最终选择不被 reset_for_workspace 丢弃
        app.desktop_workspace.active_id = Some("ws-a".into());
        app.staff.ws.reset_for_workspace(Some("ws-a".into()));
        app.set_staff_model_selection(Some("gpt-6.3-astra".into()), Some("low".into()), cx);
        app.set_staff_model_selection(Some("gpt-6-luna".into()), Some("medium".into()), cx);
        app.desktop_workspace.active_id = Some("ws-b".into());
        app.staff.ws.reset_for_workspace(Some("ws-b".into()));
    });
    cx.run_until_parked();

    let store = WorkspaceSessionStore::new(brain_dir);
    let saved_a = store
        .load_preferences("ws-a")
        .expect("读取 ws-a 磁盘偏好")
        .for_backend(BackendKind::Codex);
    assert_eq!(
        (saved_a.model.as_deref(), saved_a.effort.as_deref()),
        (Some("gpt-6-luna"), Some("medium")),
        "切换工作空间后排队写盘仍须完整落盘 ws-a 的最终选择"
    );
}
