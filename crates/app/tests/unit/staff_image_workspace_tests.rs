use super::super::error_message;
use super::MultisoulApp;
use gpui::TestAppContext;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

fn test_app(dir: &Path, cx: &mut gpui::Context<MultisoulApp>) -> MultisoulApp {
    MultisoulApp::new_with_pty_factory_and_database_paths(
        cx,
        Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
        storage::DatabasePaths::isolated_test(dir),
    )
}

fn png_bytes(color: [u8; 3]) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb(color)))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("应编码测试 PNG");
    bytes.into_inner()
}

fn write_png(dir: &Path, name: &str, color: [u8; 3]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, png_bytes(color)).expect("应写出测试 PNG");
    path
}

fn enabled_brain_settings() -> crate::app::brain_host::BrainSettings {
    crate::app::brain_host::BrainSettings {
        enabled: true,
        ..Default::default()
    }
}

/// 场景：桌面工作空间宿主没有单项目 `workspace_id` 时，粘贴和选图都必须正常落到该工作空间目录，不再误报“请先打开工作空间”。
/// 数据构造：桌面工作空间宿主（`workspace_id = None`、`active_id = Some("ws-alpha")`）；2 张不同像素颜色的 PNG（粘贴与选图各 1 张）。
/// 执行过程：分别测试未就绪（loading/disabled）拦截 → 启用幕僚后粘贴 1 张图 → 选图 1 张 → 取消选图 1 次。
/// 预期结果：loading/disabled 给出对应错误且不挂载；启用后粘贴与选图均成功落在 `.mobile-images/desktop-ws_ws-alpha/`，无误报错误，取消选图不残留上传计数或错误。
#[test]
fn desktop_workspace_paste_and_pick_use_active_workspace_without_false_error() {
    let dir = tempfile::tempdir().expect("临时目录");
    let picked_file = write_png(dir.path(), "picked.png", [11, 22, 33]);
    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| test_app(dir.path(), cx));

    host.update(cx, |app, cx| {
        app.desktop_workspace.active_id = Some("ws-alpha".into());
        app.paste_staff_image_value(
            gpui::Image::from_bytes(gpui::ImageFormat::Png, png_bytes([1, 2, 3])),
            cx,
        );
        assert_eq!(
            app.staff.error,
            Some(error_message("island.staff_loading".into())),
            "设置尚未加载时应报 loading，不能误报缺少工作空间"
        );
        assert!(
            app.current_staff_images().is_empty(),
            "未就绪时不得挂载附件"
        );

        app.apply_brain_settings(Default::default(), false, cx);
        app.pick_staff_image_with(async { None }, cx);
        assert_eq!(
            app.staff.error,
            Some(error_message("island.staff_disabled".into())),
            "幕僚关闭时选图应提示未启用，不能误报缺少工作空间"
        );

        app.apply_brain_settings(enabled_brain_settings(), false, cx);
        app.paste_staff_image_value(
            gpui::Image::from_bytes(gpui::ImageFormat::Png, png_bytes([4, 5, 6])),
            cx,
        );
    });
    cx.run_until_parked();

    host.update(cx, |app, cx| {
        assert!(
            app.staff.error.is_none(),
            "已打开桌面工作空间并启用幕僚后粘贴图片不得报错：{:?}",
            app.staff.error
        );
        assert_eq!(
            app.current_staff_images().len(),
            1,
            "粘贴图片应挂载到当前工作空间附件槽"
        );
        assert!(
            app.current_staff_images()[0].contains(".mobile-images/desktop-ws_ws-alpha/"),
            "粘贴图片应写入当前桌面工作空间独立目录：{}",
            app.current_staff_images()[0]
        );
        assert_eq!(
            app.staff_image_uploads_active(),
            0,
            "粘贴完成后在途计数应归零"
        );

        let picked = picked_file.clone();
        app.pick_staff_image_with(async move { Some(picked) }, cx);
    });
    cx.run_until_parked();

    host.update(cx, |app, cx| {
        assert!(
            app.staff.error.is_none(),
            "选图成功后不得有误报：{:?}",
            app.staff.error
        );
        assert_eq!(
            app.current_staff_images().len(),
            2,
            "选图应追加到同一工作空间附件槽"
        );
        assert!(
            app.current_staff_images()[1].contains(".mobile-images/desktop-ws_ws-alpha/"),
            "选图路径也必须落在当前桌面工作空间目录：{}",
            app.current_staff_images()[1]
        );

        app.pick_staff_image_with(async { None }, cx);
    });
    cx.run_until_parked();

    host.update(cx, |app, _| {
        assert!(app.staff.error.is_none(), "取消选图不应显示错误");
        assert_eq!(app.staff_image_uploads_active(), 0, "取消选图后计数应归零");
        assert_eq!(
            app.current_staff_images().len(),
            2,
            "取消选图不得丢失已有附件"
        );
    });
}

/// 场景：未打开工作空间时粘贴/选图必须准确报错且不触发选图或写盘；已打开单项目缺本地 route 时报连接不可用；已就绪项目写入项目自身目录。
/// 数据构造：1 个未打开工作空间的宿主；1 张测试 PNG；1 个项目路径与项目 id `desktop:ws-alpha:area-1`。
/// 执行过程：空宿主粘贴与选图（记录 picker 是否被 poll）→ 设 `workspace_root` 但无 `route` 粘贴 → 补全 `workspace_id`/`route` 后粘贴与选图。
/// 预期结果：未打开时报 `island.staff_no_workspace` 且不调用 picker、不创建 `.mobile-images`；缺 route 报 `staff.connection_unavailable`；就绪后写入 `desktop_ws-alpha_area-1`。
#[test]
fn unopened_and_project_workspaces_route_readiness_and_storage_correctly() {
    let dir = tempfile::tempdir().expect("临时目录");
    let picked_file = write_png(dir.path(), "proj.png", [70, 80, 90]);
    let mut test = TestAppContext::single();
    let (app_entity, cx) = test.add_window_view(|_, cx| test_app(dir.path(), cx));
    let picker_polled = Arc::new(AtomicBool::new(false));
    let polled_flag = picker_polled.clone();

    app_entity.update(cx, |app, cx| {
        app.apply_brain_settings(enabled_brain_settings(), false, cx);
        app.paste_staff_image_value(
            gpui::Image::from_bytes(gpui::ImageFormat::Png, png_bytes([10, 10, 10])),
            cx,
        );
        assert_eq!(
            app.staff.error,
            Some(error_message("island.staff_no_workspace".into())),
            "未打开工作空间时粘贴图片必须提示先打开工作空间"
        );
        assert!(
            app.current_staff_images().is_empty(),
            "未打开工作空间不得挂载图片"
        );

        let file = picked_file.clone();
        app.pick_staff_image_with(
            async move {
                polled_flag.store(true, Ordering::SeqCst);
                Some(file)
            },
            cx,
        );
        assert_eq!(
            app.staff.error,
            Some(error_message("island.staff_no_workspace".into())),
            "未打开工作空间时选图也必须提示先打开工作空间"
        );
    });
    cx.run_until_parked();

    assert!(
        !picker_polled.load(Ordering::SeqCst),
        "未打开工作空间时不得启动选图面板"
    );
    let images_root = storage::DatabasePaths::isolated_test(dir.path())
        .app_db_path()
        .with_extension("mobile-images");
    assert!(
        !images_root.exists(),
        "未打开工作空间时不得向磁盘写入图片目录"
    );

    app_entity.update(cx, |app, cx| {
        app.runtime.set_workspace_root(dir.path().to_path_buf());
        app.workspace_id = Some("desktop:ws-alpha:area-1".into());
        app.paste_staff_image_value(
            gpui::Image::from_bytes(gpui::ImageFormat::Png, png_bytes([20, 20, 20])),
            cx,
        );
        assert_eq!(
            app.staff.error,
            Some(error_message("staff.connection_unavailable".into())),
            "单项目已打开但未注册 route 时应报服务连接不可用，不能误报未打开工作空间"
        );

        app.workspace_route_id = Some("route-1".into());
        app.paste_staff_image_value(
            gpui::Image::from_bytes(gpui::ImageFormat::Png, png_bytes([30, 30, 30])),
            cx,
        );
    });
    cx.run_until_parked();

    app_entity.update(cx, |app, _| {
        assert!(app.staff.error.is_none(), "单项目就绪后粘贴应成功");
        assert_eq!(app.current_staff_images().len(), 1, "应挂载 1 张项目图片");
        assert!(
            app.current_staff_images()[0].contains(".mobile-images/desktop_ws-alpha_area-1/"),
            "项目实体附件必须写入项目自身目录：{}",
            app.current_staff_images()[0]
        );
    });
}

/// 场景：切换桌面工作空间或切到未打开工作空间时，已有附件必须严格按工作空间隔离，不得串工作空间。
/// 数据构造：同一宿主先后激活 `ws-a` 与 `ws-b`，各粘贴 1 张不同内容图片；模拟退出到未打开状态。
/// 执行过程：在 `ws-a` 粘贴图 A → 切到 `ws-b` 检查并粘贴图 B → 切回 `ws-a` 检查 → 清空 `active_id` 回到未打开工作空间。
/// 预期结果：切到 `ws-b` 后看不到图 A 且不会随 `ws-b` 发送；`ws-b` 粘贴写入 `desktop-ws_ws-b`；切回 `ws-a` 只恢复图 A；未打开工作空间附件为空。
#[test]
fn switching_workspaces_isolates_draft_images_and_prevents_leakage() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| test_app(dir.path(), cx));

    host.update(cx, |app, cx| {
        app.apply_brain_settings(enabled_brain_settings(), false, cx);
        app.activate_desktop_workspace_view("ws-a", cx);
        app.paste_staff_image_value(
            gpui::Image::from_bytes(gpui::ImageFormat::Png, png_bytes([100, 1, 1])),
            cx,
        );
    });
    cx.run_until_parked();

    let img_a = host.read_with(cx, |app, _| {
        assert_eq!(app.current_staff_images().len(), 1, "ws-a 应挂载图 A");
        app.current_staff_images()[0].clone()
    });
    assert!(
        img_a.contains(".mobile-images/desktop-ws_ws-a/"),
        "图 A 应位于 ws-a 目录：{img_a}"
    );

    host.update(cx, |app, cx| {
        app.activate_desktop_workspace_view("ws-b", cx);
        assert!(
            app.current_staff_images().is_empty(),
            "切到 ws-b 后绝不能把 ws-a 的附件带过来"
        );
        assert!(
            app.staff.images.is_empty(),
            "切到 ws-b 后底层 images 槽也必须已切换清空"
        );
        app.paste_staff_image_value(
            gpui::Image::from_bytes(gpui::ImageFormat::Png, png_bytes([1, 200, 1])),
            cx,
        );
    });
    cx.run_until_parked();

    let img_b = host.read_with(cx, |app, _| {
        assert_eq!(app.current_staff_images().len(), 1, "ws-b 应只挂载图 B");
        app.current_staff_images()[0].clone()
    });
    assert!(
        img_b.contains(".mobile-images/desktop-ws_ws-b/"),
        "图 B 应位于 ws-b 目录：{img_b}"
    );
    assert_ne!(img_a, img_b, "两个工作空间附件路径必须分离");

    host.update(cx, |app, cx| {
        app.activate_desktop_workspace_view("ws-a", cx);
        assert_eq!(
            app.current_staff_images(),
            std::slice::from_ref(&img_a),
            "切回 ws-a 应只恢复图 A，不得串入图 B"
        );
        app.desktop_workspace.active_id = None;
        assert!(
            app.current_staff_images().is_empty(),
            "未打开工作空间时即使尚未调用 sync，读取层也不得暴露旧工作空间附件"
        );
        app.sync_staff_images_slot();
        assert!(
            app.staff.images.is_empty(),
            "同步后未打开工作空间附件槽必须为空"
        );
    });
}

/// 场景：在工作空间 A 发起选图后尚未返回就切换到工作空间 B（或删除工作空间 A），迟到结果与错误都不得串到 B。
/// 数据构造：3 个异步 picker 通道（正常图、损坏文件、删除后迟到图），两个工作空间 `ws-a` 与 `ws-b`。
/// 执行过程：
///
/// 1. 在 `ws-a` 发起选图挂起 → 切到 `ws-b` 并验证 `ws-b` 不被阻塞、可正常粘贴图 B → 放行 `ws-a` 选图；
/// 2. 在 `ws-a` 发起选图并准备返回损坏文件 → 切到 `ws-b` → 放行 `ws-a` 失败结果；
/// 3. 在 `ws-a` 发起选图挂起 → 删除 `ws-a`（调用 `discard_staff_images_for_workspace`）→ 放行迟到文件。
///
/// 预期结果：
///
/// 1. `ws-a` 迟到图片不进入 `ws-b`，仅在切回 `ws-a` 时可见；
/// 2. `ws-a` 迟到错误不覆盖 `ws-b` 的 `staff.error`；
/// 3. 已删除工作空间的迟到图片不进入任何槽且孤儿文件被清理。
#[test]
fn inflight_image_pick_across_workspace_switch_or_delete_never_crosses_workspaces() {
    let dir = tempfile::tempdir().expect("临时目录");
    let valid_a = write_png(dir.path(), "late_a.png", [12, 34, 56]);
    let broken_a = dir.path().join("broken.txt");
    std::fs::write(&broken_a, b"not-an-image").expect("写出损坏文件");
    let deleted_a = write_png(dir.path(), "deleted_a.png", [99, 88, 77]);

    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| test_app(dir.path(), cx));

    let (tx1, rx1) = async_channel::bounded::<Option<PathBuf>>(1);
    host.update(cx, |app, cx| {
        app.apply_brain_settings(enabled_brain_settings(), false, cx);
        app.activate_desktop_workspace_view("ws-a", cx);
        app.pick_staff_image_with(async move { rx1.recv().await.ok().flatten() }, cx);
        assert_eq!(app.staff_image_uploads_active(), 1, "ws-a 正在选图");

        app.activate_desktop_workspace_view("ws-b", cx);
        assert_eq!(
            app.staff_image_uploads_active(),
            0,
            "切到 ws-b 后，ws-a 的在途选图不得阻塞 ws-b"
        );
        app.paste_staff_image_value(
            gpui::Image::from_bytes(gpui::ImageFormat::Png, png_bytes([5, 6, 7])),
            cx,
        );
    });
    cx.run_until_parked();

    tx1.try_send(Some(valid_a)).expect("发送 ws-a 选图结果");
    cx.run_until_parked();

    host.update(cx, |app, cx| {
        assert_eq!(
            app.current_staff_images().len(),
            1,
            "ws-a 迟到的选图不得串入 ws-b 当前附件列表"
        );
        assert!(
            app.current_staff_images()[0].contains(".mobile-images/desktop-ws_ws-b/"),
            "ws-b 只能保留自己的附件：{}",
            app.current_staff_images()[0]
        );

        app.activate_desktop_workspace_view("ws-a", cx);
        assert_eq!(
            app.current_staff_images().len(),
            1,
            "切回 ws-a 后应只看到 ws-a 自己的选图"
        );
        assert!(
            app.current_staff_images()[0].contains(".mobile-images/desktop-ws_ws-a/"),
            "ws-a 附件应归属 ws-a 目录：{}",
            app.current_staff_images()[0]
        );
    });

    // 2) ws-a 选到无效文件但已切到 ws-b：失败错误不得污染 ws-b。
    let (tx2, rx2) = async_channel::bounded::<Option<PathBuf>>(1);
    host.update(cx, |app, cx| {
        app.pick_staff_image_with(async move { rx2.recv().await.ok().flatten() }, cx);
        app.activate_desktop_workspace_view("ws-b", cx);
    });
    tx2.try_send(Some(broken_a)).expect("发送坏图");
    cx.run_until_parked();

    host.update(cx, |app, cx| {
        assert!(
            app.staff.error.is_none(),
            "ws-a 后台选图失败不得把错误污染到当前活跃的 ws-b：{:?}",
            app.staff.error
        );
        app.activate_desktop_workspace_view("ws-a", cx);
    });

    // 3) ws-a 发起选图后被删除：迟到结果被丢弃，不保留草稿且孤儿文件被清理。
    let (tx3, rx3) = async_channel::bounded::<Option<PathBuf>>(1);
    let expected_deleted_path = {
        let paths = storage::DatabasePaths::isolated_test(dir.path());
        let saved = super::store_picked_image(paths.app_db_path(), "desktop-ws:ws-a", &deleted_a)
            .expect("预计算目标路径");
        std::fs::remove_file(&saved).expect("移除预计算文件");
        saved
    };
    host.update(cx, |app, cx| {
        app.pick_staff_image_with(async move { rx3.recv().await.ok().flatten() }, cx);
        app.discard_staff_images_for_workspace("desktop-ws:ws-a", cx);
        app.desktop_workspace.active_id = None;
        app.sync_staff_images_slot();
    });
    tx3.try_send(Some(deleted_a))
        .expect("发送已删工作空间的迟到选图");
    cx.run_until_parked();

    host.update(cx, |app, _| {
        assert!(
            app.current_staff_images().is_empty(),
            "已删除工作空间的迟到选图不得挂载到当前界面"
        );
        assert!(
            !app.staff
                .image_drafts
                .keys()
                .any(|key| key.workspace == "desktop-ws:ws-a"),
            "已删除工作空间的迟到选图不得写回草稿"
        );
    });
    assert!(
        !Path::new(&expected_deleted_path).exists(),
        "已删除工作空间产生的孤儿图片文件应被清理：{expected_deleted_path}"
    );
}

/// 场景：工作空间单会话里已发出的图片被再次粘贴后又点移除，不得删掉已被消息引用的磁盘文件。
/// 数据构造：在 `ws-alpha` 粘贴 1 张图，写入 `staff.ws.messages` 模拟已发送，再粘贴同内容图片并移除。
/// 执行过程：粘贴图 → 模拟写入单会话消息并清空草稿 → 再次粘贴相同图 → 调用 `remove_staff_image(0)`。
/// 预期结果：草稿槽清空，但 `.mobile-images` 下被历史消息引用的文件仍然存在。
#[test]
fn removing_duplicate_workspace_draft_image_preserves_sent_message_file() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| test_app(dir.path(), cx));
    let bytes = png_bytes([42, 42, 42]);

    host.update(cx, |app, cx| {
        app.apply_brain_settings(enabled_brain_settings(), false, cx);
        app.activate_desktop_workspace_view("ws-alpha", cx);
        app.paste_staff_image_value(
            gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes.clone()),
            cx,
        );
    });
    cx.run_until_parked();

    let saved = host.update(cx, |app, cx| {
        let path = app.current_staff_images()[0].clone();
        let combined = norma::protocol::compose_image_message("看图", std::slice::from_ref(&path))
            .expect("打包图片消息");
        app.staff
            .ws
            .messages
            .push(brain::session_store::segments::SessionMessageRecord {
                seq: 1,
                at_ms: 1,
                message: norma::protocol::TaskMessage::User { text: combined },
                intent: None,
                area_id: None,
            });
        app.staff.images.clear();
        app.paste_staff_image_value(gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes), cx);
        path
    });
    cx.run_until_parked();

    host.update(cx, |app, cx| {
        assert_eq!(
            app.current_staff_images(),
            std::slice::from_ref(&saved),
            "重复粘贴相同图片应复用路径"
        );
        app.remove_staff_image(0, cx);
        assert!(app.current_staff_images().is_empty(), "移除后草稿应清空");
    });
    cx.run_until_parked();

    assert!(
        Path::new(&saved).exists(),
        "已被工作空间单会话消息引用的图片文件不得被误删：{saved}"
    );
}
