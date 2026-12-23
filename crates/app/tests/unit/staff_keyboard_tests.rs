use super::*;
use gpui::{px, size, AppContext, TestAppContext};

/// 场景：窄窗任务浮层的搜索框有焦点时进入全屏，仍应单次Escape退出。
/// 数据构造：600×800窗口、已打开任务浮层、两行未发送草稿；不启动PTY。
/// 执行过程：聚焦生产搜索框→执行全屏按钮操作→重绘→发送一次真实Escape事件。
/// 预期结果：全屏退出、浮层保持关闭；两行草稿未丢失，也没有发送新任务。
#[test]
fn staff_fullscreen_from_search_restores_keyboard_escape() {
    use gpui::Focusable;
    let dir = tempfile::tempdir().expect("isolated project");
    let paths = storage::DatabasePaths::isolated_test(dir.path());
    let mut test = TestAppContext::single();
    let mut source = None;
    let (_, cx) = test.add_window_view(|window, cx| {
        let app = cx.new(|cx| {
            MultisoulApp::new_with_pty_factory_and_database_paths(
                cx,
                Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
                paths,
            )
        });
        source = Some(app.clone());
        ui::component::Root::new(app, window, cx)
    });
    let source = source.expect("app");
    cx.simulate_resize(size(px(600.), px(800.)));
    source.update_in(cx, |app, window, cx| {
        app.screen = crate::app::AppScreen::DesktopWorkspace;
        app.staff.enabled = true;
        app.staff.sidebar_open = true;
        app.ensure_staff_inputs(window, cx);
        app.staff
            .input
            .clone()
            .expect("composer")
            .update(cx, |input, cx| {
                input.set_value("第一行\n第二行", window, cx);
            });
        app.staff
            .search
            .as_ref()
            .expect("search")
            .focus_handle(cx)
            .focus(window, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    source.update_in(cx, |app, window, cx| {
        app.toggle_staff_fullscreen(window, cx);
        assert!(
            app.focus_handle.is_focused(window),
            "搜索卸载前须把焦点交回页面"
        );
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        source.read_with(cx, |app, _| app.staff.fullscreen),
        "前置应进入全屏"
    );
    cx.simulate_keystrokes("escape");
    source.read_with(cx, |app, cx| {
        assert!(
            !app.staff.fullscreen,
            "搜索框卸载后Escape仍须到达幕僚根节点"
        );
        assert!(!app.staff.sidebar_open, "不能重新打开浮层");
        assert_eq!(
            app.staff
                .input
                .as_ref()
                .expect("composer")
                .read(cx)
                .value()
                .as_ref(),
            "第一行\n第二行",
            "切换全屏必须保留两行草稿"
        );
        assert!(app.staff.tasks.is_empty(), "切换与Escape不能发送草稿");
    });
}

/// 600px 窄窗只显示抽屉式清单。点击空归档再按 Escape，仅关闭浮层并还焦。
/// 注入两个项目内同 ID 的记录，回车重开，展开第一条后第二条不应联动。
/// 点击关闭后再按 Escape 才收起清单。浅深色均不访问历史文件。
#[test]
fn staff_wish_history_escapes_before_narrow_sidebar() {
    for theme in [ui::ThemeId::PaperBlue, ui::ThemeId::InkBlack] {
        let dir = tempfile::tempdir().expect("创建隔离数据库");
        let paths = storage::DatabasePaths::isolated_test(dir.path());
        let mut test = TestAppContext::single();
        let mut source = None;
        let (_, cx) = test.add_window_view(|window, cx| {
            let app = cx.new(|cx| {
                MultisoulApp::new_with_pty_factory_and_database_paths(
                    cx,
                    Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
                    paths,
                )
            });
            source = Some(app.clone());
            ui::component::Root::new(app, window, cx)
        });
        let source = source.expect("幕僚宿主");
        cx.simulate_resize(size(px(600.), px(700.)));
        source.update_in(cx, |app, window, cx| {
            app.theme = ui::Theme::for_id(theme);
            ui::sync_component_theme(theme, cx);
            app.screen = crate::app::AppScreen::DesktopWorkspace;
            app.desktop_workspace.active_id = Some("history-test".into());
            app.staff.ws.loaded_workspace_id = app.desktop_workspace.active_id.clone();
            app.staff.ws.loading = true;
            app.staff.ws.legacy_loaded = true;
            app.staff.enabled = true;
            app.staff.sidebar_open = true;
            app.focus_handle.focus(window, cx);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let button = cx
            .debug_bounds("staff-legacy-archive-toggle")
            .expect("历史入口");
        let input = cx.debug_bounds("staff-wish-input").expect("愿望输入框");
        let filter = cx.debug_bounds("staff-wish-filter-all").expect("全部筛选");
        assert!(
            button.bottom() <= input.top()
                && button.right() <= filter.left()
                && filter.bottom() <= input.top(),
            "历史入口应在输入框上方且不得挤压同行归属筛选，{button:?} {input:?} {filter:?}"
        );
        assert!(
            cx.debug_bounds("staff-legacy-archive-close").is_none(),
            "历史默认关闭"
        );
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            cx.debug_bounds("staff-legacy-archive-close").is_some(),
            "空归档仍有关闭按钮"
        );
        assert_eq!(
            cx.debug_bounds("staff-wish-input"),
            Some(input),
            "浮层不占用清单空间"
        );
        let trigger = source.read_with(cx, |app, _| {
            app.staff
                .ws
                .legacy_archive_trigger
                .clone()
                .expect("记录入口焦点")
        });
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(trigger.is_focused(window), "Escape 后焦点应回到归档按钮");
        });
        assert!(
            cx.debug_bounds("staff-legacy-archive-close").is_none(),
            "首次 Escape 关闭归档"
        );
        assert_eq!(
            cx.debug_bounds("staff-legacy-archive-toggle"),
            Some(button),
            "保留窄栏及入口"
        );
        source.update(cx, |app, _| {
            use brain::session_store::legacy_archive::{LegacyArchiveMessage, LegacyArchiveTask};
            app.staff.ws.legacy_archive = ["alpha", "beta"]
                .map(|project| LegacyArchiveTask {
                    id: "same-id".into(),
                    title: "归档长标题".repeat(12),
                    area_id: project.into(),
                    project_name: project.into(),
                    created_at: 1,
                    updated_at: 1,
                    messages: vec![LegacyArchiveMessage {
                        role: "user".into(),
                        text: "预览折行".repeat(18),
                    }],
                })
                .into();
        });
        cx.simulate_keystrokes("enter");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let first = cx
            .debug_bounds("staff-legacy-task-0")
            .expect("回车应重开归档");
        let second = cx.debug_bounds("staff-legacy-task-1").expect("第二条记录");
        assert!(
            first.right() < px(600.) && first.bottom() <= second.top(),
            "长标题应在窗内独占一行或多行"
        );
        cx.simulate_click(first.center(), gpui::Modifiers::none());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let preview = cx.debug_bounds("staff-legacy-preview").expect("展开预览");
        let next = cx
            .debug_bounds("staff-legacy-task-1")
            .expect("同 ID 记录仍可见");
        assert!(
            preview.top() >= first.bottom() && preview.bottom() <= next.top(),
            "仅第一条记录展开，不覆盖下一项目"
        );
        assert_eq!(next.size, second.size, "第二个项目的标题高度应保持不变");
        let close = cx
            .debug_bounds("staff-legacy-archive-close")
            .expect("标题栏关闭按钮");
        cx.simulate_click(close.center(), gpui::Modifiers::none());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            cx.debug_bounds("staff-legacy-preview").is_none(),
            "点关闭后卸载预览"
        );
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            cx.debug_bounds("staff-wish-list").is_none(),
            "再次 Escape 关闭窄栏"
        );
    }
}
