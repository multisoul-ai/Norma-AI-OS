//! 工作空间幕僚模型/强度接口、保存恢复、隔离、发送快照、进行中切换提示与真实 ACP 连续性单元测试。

use super::resolve_workspace_turn_model_options;
use crate::app::brain_host::{BackendCatalog, BrainSettings, ModelPair};
use crate::app::MultisoulApp;
use brain::model_config::{BackendConfigCatalog, EffortChoice, ModelCapability};
use brain::session_store::preferences::WorkspaceModelOverride;
use brain::session_store::WorkspaceSessionStore;
use brain::{BackendKind, Strategy};
use gpui::{AppContext, TestAppContext};
use norma::protocol::{ReplyTrigger, StaffReply, TaskMessage};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use ui::component::input::TextareaState;

pub(super) struct ScopedBrainDir {
    previous: Option<std::ffi::OsString>,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl ScopedBrainDir {
    pub(super) fn set(dir: &Path) -> Self {
        let guard = super::super::STAFF_BRAIN_DIR_TEST_LOCK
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

impl Drop for ScopedBrainDir {
    fn drop(&mut self) {
        match &self.previous {
            Some(val) => std::env::set_var("NORMA_BRAIN_DIR", val),
            None => std::env::remove_var("NORMA_BRAIN_DIR"),
        }
    }
}

pub(super) fn test_app(dir: &Path, cx: &mut gpui::Context<MultisoulApp>) -> MultisoulApp {
    MultisoulApp::new_with_pty_factory_and_database_paths(
        cx,
        Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
        storage::DatabasePaths::isolated_test(dir),
    )
}

fn effort(id: &str, name: &str) -> EffortChoice {
    EffortChoice {
        id: id.into(),
        name: name.into(),
    }
}

pub(super) fn codex_catalog() -> BackendConfigCatalog {
    let full_efforts = vec![
        effort("low", "Low"),
        effort("medium", "Medium"),
        effort("high", "High"),
        effort("xhigh", "Extra High"),
    ];
    BackendConfigCatalog {
        models: vec![
            ModelCapability {
                id: "gpt-6.3-astra".into(),
                name: "GPT-6.3 Astra".into(),
                efforts: full_efforts.clone(),
            },
            ModelCapability {
                id: "gpt-6-luna".into(),
                name: "GPT-6 Luna".into(),
                efforts: vec![effort("low", "Low"), effort("medium", "Medium")],
            },
            ModelCapability {
                id: "fixed-no-effort".into(),
                name: "Fixed Model".into(),
                efforts: Vec::new(),
            },
        ],
        default_model_id: Some("gpt-6.3-astra".into()),
        effort_config_id: Some("reasoning_effort".into()),
        default_efforts: full_efforts,
        default_effort_id: Some("medium".into()),
    }
}

pub(super) fn enabled_codex_settings() -> BrainSettings {
    BrainSettings {
        enabled: true,
        backend: Some(BackendKind::Codex),
        strategy: Strategy::Quality,
        ..BrainSettings::default()
    }
}

/// 场景：在工作空间 A 内查询真实能力选项、保存选择、恢复默认，并验证跨工作空间隔离与重启持久化恢复。
/// 数据构造：隔离 `NORMA_BRAIN_DIR`；Codex 后端目录含 3 个不同强度能力的模型；准备 ws-alpha 与 ws-beta。
/// 执行过程：读取 `staff_model_options` → 在 ws-alpha 调用 `set_staff_model_selection` → 切到 ws-beta 验证默认 → 切回 ws-alpha 重新加载验证落盘恢复 → 调用 `(None, None)` 恢复默认。
/// 预期结果：
///   - 正断言：选项严格反映真实 4/2/0 档位；ws-alpha 落盘重启后还原；恢复默认后 selection 回到 `(None, None)`；
///   - 负断言：ws-beta 不受 ws-alpha 影响，全局 `BrainSettings` 未被改写。
#[test]
fn staff_model_options_and_selection_persist_per_workspace_and_restore_default() {
    let dir = tempfile::tempdir().expect("tempdir");
    let brain_dir = dir.path().join("brain");
    let _env = ScopedBrainDir::set(&brain_dir);

    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| test_app(dir.path(), cx));

    host.update(cx, |app, cx| {
        app.desktop_workspace.active_id = Some("ws-alpha".into());
        app.apply_brain_settings(enabled_codex_settings(), false, cx);
        app.set_brain_installed_for_test(vec![BackendKind::Codex]);
        app.set_brain_catalog_for_test(BackendKind::Codex, BackendCatalog::Ready(codex_catalog()));

        let options = app.staff_model_options(cx);
        assert_eq!(options.len(), 3, "应返回全部 3 个真实探测模型");
        assert_eq!(options[0].0, "gpt-6.3-astra");
        assert_eq!(options[0].2.len(), 4, "Astra 应暴露 4 档强度");
        assert_eq!(options[1].2.len(), 2, "Luna 应仅暴露真实支持的 2 档强度");
        assert!(options[2].2.is_empty(), "不支持强度的模型不得虚构档位");
        assert_eq!(
            app.staff_model_selection(cx),
            (None, None),
            "初始选择应为默认"
        );

        app.set_staff_model_selection(Some("gpt-6-luna".into()), Some("low".into()), cx);
        assert!(
            app.staff.error.is_none(),
            "合法模型与强度不应报错：{:?}",
            app.staff.error
        );
        assert_eq!(
            app.staff_model_selection(cx),
            (Some("gpt-6-luna".into()), Some("low".into())),
            "当前工作空间应立即反映新选择"
        );
    });
    cx.run_until_parked();

    let store = WorkspaceSessionStore::new(brain_dir.clone());
    let saved_alpha = store
        .load_preferences("ws-alpha")
        .expect("ws-alpha 偏好应已落盘");
    assert_eq!(
        saved_alpha.for_backend(BackendKind::Codex),
        WorkspaceModelOverride {
            model: Some("gpt-6-luna".into()),
            effort: Some("low".into()),
        },
        "磁盘文件应保存 ws-alpha 的模型与强度"
    );
    assert!(
        store
            .load_preferences("ws-beta")
            .expect("ws-beta")
            .for_backend(BackendKind::Codex)
            .is_default(),
        "ws-beta 磁盘偏好不得受 ws-alpha 影响"
    );

    host.update(cx, |app, cx| {
        app.desktop_workspace.active_id = Some("ws-beta".into());
        app.staff.ws.reset_for_workspace(Some("ws-beta".into()));
        app.apply_loaded_workspace_model_preferences(store.load_preferences("ws-beta"));
        assert_eq!(
            app.staff_model_selection(cx),
            (None, None),
            "ws-beta 必须保持默认"
        );

        app.desktop_workspace.active_id = Some("ws-alpha".into());
        app.staff.ws.reset_for_workspace(Some("ws-alpha".into()));
        app.apply_loaded_workspace_model_preferences(store.load_preferences("ws-alpha"));
        assert_eq!(
            app.staff_model_selection(cx),
            (Some("gpt-6-luna".into()), Some("low".into())),
            "重新进入 ws-alpha 必须恢复上次保存的选择"
        );

        app.set_staff_model_selection(None, None, cx);
        assert_eq!(
            app.staff_model_selection(cx),
            (None, None),
            "恢复默认后选择应归空"
        );
        let global = app.brain_effective_settings(cx).expect("全局配置仍存在");
        assert_eq!(global.strategy, Strategy::Quality, "不得篡改全局策略");
        assert_eq!(
            global.models_for(BackendKind::Codex).main,
            None,
            "不得篡改全局主模型"
        );
        assert_eq!(
            global.models_for(BackendKind::Codex).approval,
            None,
            "不得篡改全局审批模型"
        );
    });
    cx.run_until_parked();

    assert!(
        store
            .load_preferences("ws-alpha")
            .expect("reload")
            .for_backend(BackendKind::Codex)
            .is_default(),
        "恢复默认应持久化清空该后端覆写"
    );
}

/// 场景：当全局或目录默认模型不在原始模型列表第 0 位时，`staff_model_options` 将其置顶以对齐 UI 默认强度解析。
/// 数据构造：Codex 目录中 `gpt-6-luna` 位于第 1 位，全局设置把主模型钉为 `gpt-6-luna`。
/// 预期结果：返回选项首项为 `gpt-6-luna`（仅含 2 档强度），其余模型保持相对顺序；且仅改强度 `(None, Some("low"))` 通过校验。
#[test]
fn staff_model_options_orders_effective_default_first_for_default_effort_alignment() {
    let dir = tempfile::tempdir().expect("tempdir");
    let brain_dir = dir.path().join("brain");
    let _env = ScopedBrainDir::set(&brain_dir);

    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| test_app(dir.path(), cx));

    host.update(cx, |app, cx| {
        let mut settings = enabled_codex_settings();
        settings.backend_models.insert(
            BackendKind::Codex,
            ModelPair {
                main: Some("gpt-6-luna".into()),
                approval: None,
            },
        );
        app.desktop_workspace.active_id = Some("ws-order".into());
        app.apply_brain_settings(settings, false, cx);
        app.set_brain_installed_for_test(vec![BackendKind::Codex]);
        app.set_brain_catalog_for_test(BackendKind::Codex, BackendCatalog::Ready(codex_catalog()));

        let options = app.staff_model_options(cx);
        let ids: Vec<&str> = options.iter().map(|m| m.0.as_str()).collect();
        assert_eq!(
            ids,
            vec!["gpt-6-luna", "gpt-6.3-astra", "fixed-no-effort"],
            "默认生效模型应排在首项，且不打乱其余模型顺序"
        );
        assert_eq!(options[0].2.len(), 2, "首项强度应为 Luna 真实支持的 2 档");

        app.set_staff_model_selection(None, Some("xhigh".into()), cx);
        assert!(
            app.staff.error.is_some(),
            "默认模型 Luna 不支持 xhigh，必须拒绝"
        );
        app.set_staff_model_selection(None, Some("low".into()), cx);
        assert!(
            app.staff.error.is_none(),
            "默认模型 Luna 支持 low，应保存成功"
        );
        assert_eq!(
            app.staff_model_selection(cx),
            (None, Some("low".into())),
            "仅覆写强度时模型仍为 None"
        );
    });
    cx.run_until_parked();
}

/// 场景：流式回复进行中切换模型与强度时，不中断当前回复、保留历史/草稿/附件/关联愿望/Worker，并显式弹「下条生效」提示。
/// 数据构造：ws-alpha 置为 `generating = true`，挂载未取消 `turn_cancel`、运行中 `streaming_reply`、草稿文本、图片附件、愿望关联及 1 张画布 Worker 卡。
/// 执行过程：在回复进行中调用 `set_staff_model_selection(Some("gpt-6.3-astra"), Some("xhigh"), cx)`。
/// 预期结果：
///   - 正断言：弹出 `staff.model.next_turn_toast` 提示；新选择写入当前工作空间；发送时快照不受后续切换污染；
///   - 负断言：`turn_cancel` 未被置位，`streaming_reply` / `messages` / 草稿 / 图片 / 愿望关联 / Worker 卡片均未被清除或改动。
#[test]
fn mid_turn_switch_shows_next_turn_toast_and_preserves_inflight_draft_attachments_and_workers() {
    let dir = tempfile::tempdir().expect("tempdir");
    let brain_dir = dir.path().join("brain");
    let _env = ScopedBrainDir::set(&brain_dir);

    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|window, cx| {
        let mut app = test_app(dir.path(), cx);
        let input = cx.new(|cx| {
            let mut ta = TextareaState::new(window, cx);
            ta.set_value("未发送的草稿内容", window, cx);
            ta
        });
        app.staff.input = Some(input);
        app
    });

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_check = cancel.clone();
    host.update(cx, |app, cx| {
        app.desktop_workspace.active_id = Some("ws-alpha".into());
        app.apply_brain_settings(enabled_codex_settings(), false, cx);
        app.set_brain_installed_for_test(vec![BackendKind::Codex]);
        app.set_brain_catalog_for_test(BackendKind::Codex, BackendCatalog::Ready(codex_catalog()));

        // 创建 1 张画布 Worker 卡片以验证切换幕僚模型不影响 Worker
        let worker_node = app.runtime.create_staff_worker(
            canvas::AgentProfile::Codex,
            "Codex Worker".into(),
            canvas::CanvasRect::new(0.0, 0.0, 320.0, 220.0),
            "dispatch-1".into(),
        );
        app.runtime
            .set_staff_model(worker_node, "worker-pinned-model".into());

        // 构造进行中回复、历史、图片附件与关联愿望
        app.staff.ws.generating = true;
        app.staff.ws.turn_cancel = Some(cancel.clone());
        let mut reply = StaffReply::new(1, ReplyTrigger::User);
        reply.push_text("正在流式输出前半段");
        app.staff.ws.streaming_reply = Some(reply);
        app.staff
            .ws
            .messages
            .push(brain::session_store::segments::SessionMessageRecord {
                seq: 1,
                at_ms: 10,
                message: TaskMessage::User {
                    text: "历史第一句".into(),
                },
                intent: None,
                area_id: None,
            });
        app.staff.ws.attached_wish_id = Some("wish-1".into());
        app.sync_staff_images_slot();
        app.staff.images.push("/tmp/fake-attachment.png".into());

        // 冻结发送时快照（切换前为默认）
        let before_snapshot = app.snapshot_workspace_model_preferences();

        // 进行中切换模型与强度
        app.set_staff_model_selection(Some("gpt-6.3-astra".into()), Some("xhigh".into()), cx);

        assert!(
            !cancel_check.load(Ordering::Relaxed),
            "进行中切换模型绝不能取消当前回复"
        );
        assert!(app.staff.ws.generating, "当前回复必须保持运行中");
        assert_eq!(
            app.staff.ws.streaming_reply.as_ref().map(|r| r.text()),
            Some("正在流式输出前半段".to_owned()),
            "当前流式回复正文必须保留"
        );
        assert_eq!(app.staff.ws.messages.len(), 1, "对话历史必须保留");
        assert_eq!(
            app.staff
                .input
                .as_ref()
                .map(|i| i.read(cx).value().to_string()),
            Some("未发送的草稿内容".to_owned()),
            "输入框草稿必须完整保留"
        );
        assert_eq!(
            app.current_staff_images(),
            &["/tmp/fake-attachment.png".to_owned()],
            "已挂载图片附件必须完整保留"
        );
        assert_eq!(
            app.staff.ws.attached_wish_id.as_deref(),
            Some("wish-1"),
            "关联愿望芯片必须完整保留"
        );
        assert_eq!(
            app.staff.toast.as_ref().map(|t| t.text.clone()),
            Some(ui::i18n::message("staff.model.next_turn_toast", &[])),
            "进行中切换必须弹出「将在下一条消息生效」提示"
        );

        // 验证发送时快照不受后续切换影响，且新快照包含新配置
        let settings = enabled_codex_settings();
        let cat = codex_catalog();
        let turn1 = resolve_workspace_turn_model_options(
            BackendKind::Codex,
            &settings,
            &before_snapshot,
            Some(&cat),
        )
        .expect("旧快照应按策略解析");
        assert_eq!(turn1.model, None, "切换前发送快照仍沿用默认模型");
        assert_eq!(
            turn1.effort.as_deref(),
            Some("high"),
            "切换前发送快照仍沿用 Quality 策略强度 high"
        );
        let after_snapshot = app.snapshot_workspace_model_preferences();
        let turn2 = resolve_workspace_turn_model_options(
            BackendKind::Codex,
            &settings,
            &after_snapshot,
            Some(&cat),
        )
        .expect("新快照应使用新选择");
        assert_eq!(turn2.model.as_deref(), Some("gpt-6.3-astra"));
        assert_eq!(turn2.effort.as_deref(), Some("xhigh"));

        // 验证画布 Worker 卡片未被改动
        assert!(
            app.runtime.document.node(worker_node).is_some(),
            "Worker 卡片必须不受影响"
        );
    });
    cx.run_until_parked();
}
