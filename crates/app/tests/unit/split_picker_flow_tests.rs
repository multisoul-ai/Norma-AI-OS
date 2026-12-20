use super::*;
use crate::app::background_project::PreparedProject;
use canvas::{AgentProfile, CanvasNodeKind, SplitDirection, Vec2};
use gpui::{px, size, AppContext as _, KeyDownEvent, Keystroke, TestAppContext};
use runtime::InputMode;

fn dispatch_key(
    session: &gpui::Entity<MultisoulApp>,
    keystroke: &str,
    cx: &mut gpui::VisualTestContext,
) {
    let parsed = Keystroke::parse_with_os(keystroke, gpui::OperatingSystem::Mac)
        .unwrap_or_else(|e| panic!("测试按键 {keystroke} 解析失败: {e}"));
    let event = KeyDownEvent {
        keystroke: parsed,
        is_held: false,
        prefer_character_input: false,
    };
    session.update_in(cx, |app, window, cx| {
        app.on_key_down(&event, window, cx);
    });
    cx.run_until_parked();
}

fn with_desktop_host_and_project_fixture(
    run: impl FnOnce(
        gpui::Entity<MultisoulApp>,
        gpui::Entity<MultisoulApp>,
        &mut gpui::VisualTestContext,
    ),
) {
    let temp = tempfile::tempdir().expect("应创建隔离测试目录");
    let root = temp.path().join("split-project");
    std::fs::create_dir(&root).expect("应创建项目目录");
    let root = root.canonicalize().expect("应规范化目录");
    let paths = storage::DatabasePaths::isolated_test(&temp.path().join("data"));
    let store = storage::AppStore::initialize(&paths).expect("应初始化隔离数据库");
    let catalog = store.desktop_workspace_store();
    let workspace = catalog.create("Split Flow").expect("应创建工作空间");
    let area = catalog
        .add_project(&workspace.id, &root)
        .expect("应添加项目");
    let prepared =
        PreparedProject::load_for_desktop(paths.clone(), area.clone()).expect("应准备项目会话");

    let mut test = TestAppContext::single();
    let (host, cx) =
        test.add_window_view(|_, cx| MultisoulApp::new_with_database_context(cx, paths, store));
    cx.simulate_resize(size(px(1280.0), px(800.0)));
    cx.run_until_parked();

    let session = cx.new(|cx| {
        let mut app = MultisoulApp::from_background_project(prepared, cx);
        app.desktop_host = Some(host.downgrade());
        app.motion.reduce_motion = true;
        app.runtime.set_pty_factory(Box::new(|_, _, _, tx| {
            Ok(Box::new(terminal::TestPtyBackend::echo(tx)))
        }));
        app
    });
    host.update(cx, |app, _| {
        app.screen = AppScreen::DesktopWorkspace;
        app.desktop_workspace.workspaces = vec![workspace.clone()];
        app.desktop_workspace.active_id = Some(workspace.id.clone());
        app.desktop_workspace.areas = vec![area.clone()];
        app.desktop_workspace.expanded_area_id = Some(area.id.clone());
        app.desktop_workspace
            .sessions
            .insert((workspace.id.clone(), area.id.clone()), session.clone());
    });
    session.update_in(cx, |app, window, _| {
        app.sync_desktop_embedded_canvas_size(Vec2::new(1252.0, 645.0), window);
    });
    run(host, session, cx);
}

fn with_desktop_project_fixture(
    run: impl FnOnce(gpui::Entity<MultisoulApp>, &mut gpui::VisualTestContext),
) {
    with_desktop_host_and_project_fixture(|_, session, cx| run(session, cx));
}

/// 场景：完整两步分屏快捷键流程与嵌套分屏——先 ⌘1 建 Terminal，再 ⌘R → ⌘2 向右分屏建 Claude，
/// 再 ⌘⇧R → 3 向下分屏建 Codex，最后普通 ⌘1 兼容原有顶层网格新建方式。
/// 数据构造：1280×800 桌面项目画布，内嵌画布 1252×645，使用 TestPtyBackend 隔离真实子进程。
/// 执行过程：
///   1. 按 ⌘1 创建第一张 Terminal（T1），断言自动聚焦且无分屏。
///   2. 按 ⌘R 进入向右分屏待选态，再不断开 ⌘ 按 ⌘2 创建 Claude（C1）。
///   3. 断言 T1 在左、C1 在右且等宽，焦点切至 C1，CardLayout 含分屏。
///   4. 按 ⌘⇧R 进入向下分屏，再按裸数字 3 创建 Codex（X1）。
///   5. 断言左一右二嵌套布局（T1 左半、C1 右上、X1 右下），焦点切至 X1。
///   6. 非分屏态按 ⌘1 创建 T2，断言兼容原有顶层网格新建（T2 成为新 root，分屏子树保留）。
///
/// 预期结果：
///   - 正断言：四张卡片类型、几何位置、聚焦目标和 splits 关系全部符合预期。
///   - 负断言：普通 ⌘1 不应吞掉已有分屏，也不应误触发选卡浮层。
#[test]
fn split_shortcut_creates_nested_claude_and_codex_while_preserving_cmd_123() {
    with_desktop_project_fixture(|session, cx| {
        dispatch_key(&session, "cmd-1", cx);
        let t1 = session.read_with(cx, |app, _| {
            assert_eq!(
                app.runtime.document.nodes().len(),
                1,
                "⌘1 应创建首张 Terminal"
            );
            assert!(
                !app.interaction.split_flow.is_open(),
                "常规 ⌘1 不应打开分屏浮层"
            );
            let id = app.runtime.document.nodes()[0].id;
            assert_eq!(
                app.runtime.focus.mode(),
                InputMode::NodeFocused(id),
                "新终端应自动聚焦"
            );
            id
        });

        dispatch_key(&session, "cmd-r", cx);
        session.read_with(cx, |app, _| {
            assert!(
                app.interaction.split_flow.is_open(),
                "⌘R 应打开待分屏选卡浮层"
            );
            let mode = app
                .interaction
                .split_flow
                .session()
                .expect("分屏会话应存在")
                .mode;
            let area = canvas::CanvasRect::new(0.0, 0.0, 1252.0, 645.0);
            let preview = app
                .split_preview_canvas_rect(mode, area, 1.0)
                .expect("应计算出分屏预览槽");
            assert!(
                preview.origin.x > 600.0 && preview.size.x > 500.0,
                "单卡向右分屏预览槽应落在画布右半区而非 1/3 卡片内部: {preview:?}"
            );
        });

        dispatch_key(&session, "cmd-2", cx);
        let c1 = session.read_with(cx, |app, _| {
            assert!(!app.interaction.split_flow.is_open(), "选卡后应关闭分屏浮层");
            assert_eq!(app.runtime.document.nodes().len(), 2, "⌘R → ⌘2 应新增 Claude 卡片");
            assert!(app.runtime.document.layout.has_splits(), "应写入分屏关系");
            let c1_node = &app.runtime.document.nodes()[1];
            assert!(
                matches!(&c1_node.kind, CanvasNodeKind::Agent(spec) if spec.profile == AgentProfile::Claude),
                "第二张卡片应为 Claude"
            );
            let t1_bounds = app.runtime.document.node(t1).expect("T1 应存在").bounds;
            assert!(
                c1_node.bounds.origin.x > t1_bounds.origin.x + t1_bounds.size.x,
                "右分后的 Claude 应位于 T1 右侧"
            );
            assert!(
                (c1_node.bounds.size.x - t1_bounds.size.x).abs() < 2.0,
                "左右两卡应等宽"
            );
            assert_eq!(
                app.runtime.focus.mode(),
                InputMode::NodeFocused(c1_node.id),
                "右分后焦点应自动移至 Claude 卡片"
            );
            c1_node.id
        });

        dispatch_key(&session, "cmd-shift-r", cx);
        session.read_with(cx, |app, _| {
            assert!(
                app.interaction.split_flow.is_open(),
                "⌘⇧R 应打开向下分屏选卡浮层"
            );
        });

        dispatch_key(&session, "3", cx);
        session.read_with(cx, |app, _| {
            assert!(!app.interaction.split_flow.is_open(), "按裸数字 3 确认后应关闭浮层");
            assert_eq!(app.runtime.document.nodes().len(), 3, "应新增 Codex 卡片");
            let x1_node = &app.runtime.document.nodes()[2];
            assert!(
                matches!(&x1_node.kind, CanvasNodeKind::Agent(spec) if spec.profile == AgentProfile::Codex),
                "第三张卡片应为 Codex"
            );
            let t1_bounds = app.runtime.document.node(t1).expect("T1 应存在").bounds;
            let c1_bounds = app.runtime.document.node(c1).expect("C1 应存在").bounds;
            assert!(
                x1_node.bounds.origin.y > c1_bounds.origin.y + c1_bounds.size.y,
                "下分后的 Codex 应位于 Claude 下方"
            );
            assert!(
                (x1_node.bounds.origin.x - c1_bounds.origin.x).abs() < 2.0,
                "Codex 与 Claude 应同列对齐"
            );
            assert!(
                t1_bounds.size.y > c1_bounds.size.y * 1.8,
                "左侧 T1 应继续保持通栏高度"
            );
            assert_eq!(
                app.runtime.focus.mode(),
                InputMode::NodeFocused(x1_node.id),
                "下分后焦点应自动移至 Codex 卡片"
            );
        });

        // 兼容现有 ⌘1 快速构建：非分屏态按 ⌘1 新增顶层 root 终端，保留已有分屏树。
        dispatch_key(&session, "cmd-1", cx);
        session.read_with(cx, |app, _| {
            assert_eq!(
                app.runtime.document.nodes().len(),
                4,
                "常规 ⌘1 应继续新建第四张卡片"
            );
            assert!(
                app.runtime.document.layout.has_splits(),
                "常规 ⌘1 不得清空既有分屏子树"
            );
            assert!(
                !app.interaction.split_flow.is_open(),
                "常规 ⌘1 不应进入分屏态"
            );
        });
    });
}

/// 场景：待分屏浮层打开时，按另一方向键原地切换方向，按 Esc 取消且绝不向聚焦终端 PTY 泄漏按键。
/// 数据构造：已有一张聚焦 Terminal；在待分屏态按 ⌘R → ⌘⇧R → escape。
/// 执行过程：
///   1. ⌘1 建卡并聚焦。
///   2. ⌘R 打开向右分屏 → ⌘⇧R 切换为向下分屏 → Esc 取消。
///
/// 预期结果：
///   - 正断言：切方向后模式为 Down，Esc 后浮层关闭且卡片数仍为 1，焦点仍在原 Terminal。
///   - 负断言：原 Terminal 不应丢失聚焦（不能被 Esc 退焦），也不应新增卡片。
#[test]
fn split_picker_switches_direction_and_escape_cancels_without_exiting_focus() {
    with_desktop_project_fixture(|session, cx| {
        dispatch_key(&session, "cmd-1", cx);
        let t1 = session.read_with(cx, |app, _| app.runtime.document.nodes()[0].id);

        dispatch_key(&session, "cmd-r", cx);
        dispatch_key(&session, "cmd-shift-r", cx);
        session.read_with(cx, |app, _| {
            let mode = app
                .interaction
                .split_flow
                .session()
                .expect("浮层应打开")
                .mode;
            assert!(
                matches!(
                    mode,
                    runtime::PendingSplitMode::Split {
                        direction: SplitDirection::Down,
                        ..
                    }
                ),
                "在待分屏态按 ⌘⇧R 应原地切为向下分屏"
            );
        });

        dispatch_key(&session, "escape", cx);
        session.read_with(cx, |app, _| {
            assert!(!app.interaction.split_flow.is_open(), "Esc 应取消待分屏态");
            assert_eq!(app.runtime.document.nodes().len(), 1, "取消后不得新建卡片");
            assert_eq!(
                app.runtime.focus.mode(),
                InputMode::NodeFocused(t1),
                "取消分屏态不应破坏原卡片聚焦状态"
            );
        });
    });
}

/// 场景：桌面异步 Agent 分屏创建期间，若原目标卡片在目录校验完成前被关闭，
/// 应安全降级为常规网格新建，而不是丢弃创建请求或产生悬空分屏引用。
/// 数据构造：已有 T1；发起向右分屏创建 Codex 后立刻删除 T1，再推进异步队列。
/// 执行过程：⌘1 建 T1 → 发起 spawn_agent_card_with_split(Codex, Some(T1, Right)) →
///   在 run_until_parked 前 close_node_through_route(T1) → run_until_parked。
/// 预期结果：
///   - 正断言：新 Codex 卡片依然成功创建（总计 1 张卡片）。
///   - 负断言：layout 不得残留指向已删 T1 的分屏边。
#[test]
fn desktop_split_agent_falls_back_to_grid_if_target_removed_during_validation() {
    with_desktop_project_fixture(|session, cx| {
        dispatch_key(&session, "cmd-1", cx);
        let t1 = session.read_with(cx, |app, _| app.runtime.document.nodes()[0].id);

        session.update_in(cx, |app, window, cx| {
            app.spawn_agent_card_with_split(
                AgentProfile::Codex,
                Some(runtime::SplitRequest {
                    target: t1,
                    direction: SplitDirection::Right,
                }),
                window,
                cx,
            );
            assert!(
                app.close_node_through_route(t1, window, cx),
                "应在异步校验完成前移除原分屏目标"
            );
        });
        cx.run_until_parked();

        session.read_with(cx, |app, _| {
            assert_eq!(
                app.runtime.document.nodes().len(),
                1,
                "原目标消失时应安全降级为普通新建，不丢失用户创建的 Codex"
            );
            assert!(
                matches!(
                    &app.runtime.document.nodes()[0].kind,
                    CanvasNodeKind::Agent(spec) if spec.profile == AgentProfile::Codex
                ),
                "降级后创建的卡片应是 Codex"
            );
            assert!(
                !app.runtime.document.layout.has_splits(),
                "目标已删时不得写入指向失效节点的分屏关系"
            );
        });
    });
}

/// 场景：用户在 Settings 中改绑的新建 Agent 快捷键（如把 Codex 改到 ⌘0）在待分屏态同样自动生效。
/// 数据构造：已有 Terminal T1；把 NewCodexAgent 覆盖为 cmd-0。
/// 执行过程：按 ⌘R 打开待分屏态 → 按自定义键 cmd-0。
/// 预期结果：
///   - 正断言：在 T1 右侧成功创建 Codex 并写入分屏关系。
///   - 负断言：浮层应关闭，不应忽略自定义绑定。
#[test]
fn split_picker_honors_user_customized_agent_shortcut() {
    with_desktop_project_fixture(|session, cx| {
        dispatch_key(&session, "cmd-1", cx);
        session.update(cx, |app, _| {
            app.shortcuts
                .begin_recording(ShortcutCommandId::NewCodexAgent);
            let parsed = Keystroke::parse_with_os("cmd-0", gpui::OperatingSystem::Mac)
                .expect("cmd-0 应可解析");
            assert!(
                app.shortcuts.record_keystroke(&parsed),
                "应成功录制自定义快捷键 cmd-0"
            );
            assert!(
                !app.shortcuts.status.is_error,
                "录制 cmd-0 不应报错: {:?}",
                app.shortcuts.status.message
            );
        });

        dispatch_key(&session, "cmd-r", cx);
        dispatch_key(&session, "cmd-0", cx);

        session.read_with(cx, |app, _| {
            assert!(
                !app.interaction.split_flow.is_open(),
                "自定义键确认后应关闭浮层"
            );
            assert_eq!(
                app.runtime.document.nodes().len(),
                2,
                "应通过自定义键分屏创建第二张卡片"
            );
            assert!(app.runtime.document.layout.has_splits(), "应建立分屏关系");
            assert!(
                matches!(
                    &app.runtime.document.nodes()[1].kind,
                    CanvasNodeKind::Agent(spec) if spec.profile == AgentProfile::Codex
                ),
                "应创建自定义键对应的 Codex 卡片"
            );
        });
    });
}

/// 场景：分屏快捷键默认绑定为 ⌘R / ⌘⇧R 并归类在 Layout 分组，避开 DeleteCard 的 ⌘D。
/// 数据构造：使用默认偏好生成 effective_shortcuts 列表。
/// 执行过程：查询 SplitRight 与 SplitDown 的默认键位、分组与可编辑标记。
/// 预期结果：
///   - 正断言：SplitRight=cmd-r、SplitDown=cmd-shift-r，均归属 settings.layout 且可编辑。
///   - 负断言：两者均不得与 DeleteCard 的 cmd-d 冲突。
#[test]
fn split_shortcuts_default_to_cmd_r_and_cmd_shift_r_in_layout_category() {
    let effective =
        crate::shortcuts::effective_shortcuts(&crate::shortcuts::ShortcutPreferences::default());
    let right = effective
        .iter()
        .find(|entry| entry.command == ShortcutCommandId::SplitRight)
        .expect("SplitRight 应存在于有效快捷键表");
    let down = effective
        .iter()
        .find(|entry| entry.command == ShortcutCommandId::SplitDown)
        .expect("SplitDown 应存在于有效快捷键表");

    assert_eq!(
        right.current_keystroke.as_deref(),
        Some("cmd-r"),
        "Split Right 默认应使用 Cmd+R，避开已占用的 Cmd+D"
    );
    assert_eq!(
        down.current_keystroke.as_deref(),
        Some("cmd-shift-r"),
        "Split Down 默认应使用 Cmd+Shift+R"
    );
    assert_eq!(
        right.category, "settings.layout",
        "Split Right 应归类在 Layout 分组"
    );
    assert_eq!(
        down.category, "settings.layout",
        "Split Down 应归类在 Layout 分组"
    );
    assert!(
        right.editable && down.editable,
        "分屏快捷键应支持在 Settings 中改键"
    );
    assert_ne!(
        right.current_keystroke.as_deref(),
        Some("cmd-d"),
        "Split Right 不得与 DeleteCard 的 Cmd+D 冲突"
    );
}

/// 场景：桌面工作区已展开项目、焦点在宿主时按 ⌘R，不得触发 GPUI 实体重入 update panic。
/// 数据构造：宿主（AppScreen::DesktopWorkspace）挂载已展开子项目，建 2 张终端卡使无选中时
/// split_target() 返回 None（单卡会自动回退为唯一目标）。
/// 执行过程：清空焦点与选中后从宿主派发 cmd-r（命中 Rejected → set_split_notice）；再选中首卡
/// 后从宿主派发 cmd-r（命中 Opened → clear_split_notice）。
/// 预期结果：正断言双端提示先同步为 chrome.split_select，再随浮层打开和焦点切入子项目而清空；
/// 负断言全程不 panic、拒绝时不打开浮层且两次均保持 2 张卡片。
#[test]
fn host_forwarded_split_shortcut_syncs_and_clears_notice_without_reentrant_panic() {
    with_desktop_host_and_project_fixture(|host, session, cx| {
        dispatch_key(&session, "cmd-1", cx);
        dispatch_key(&session, "cmd-1", cx);
        let t1 = session.update(cx, |app, _| {
            let id = app.runtime.document.nodes()[0].id;
            app.runtime.focus.exit_to_canvas();
            app.runtime.selection.clear();
            id
        });

        dispatch_key(&host, "cmd-r", cx);
        let expected = Some(ui::i18n::LocalizedText::new("chrome.split_select"));
        session.read_with(cx, |app, _| {
            assert!(
                !app.interaction.split_flow.is_open(),
                "多卡无选中时宿主转发 ⌘R 不应打开分屏浮层"
            );
            assert_eq!(app.workspace_state.error, expected, "子项目应记录选卡提示");
            assert_eq!(app.runtime.document.nodes().len(), 2, "拒绝分屏不得新增卡");
        });
        host.read_with(cx, |app, _| {
            assert_eq!(app.desktop_workspace.error, expected, "宿主应同步选卡提示");
        });

        session.update(cx, |app, _| app.runtime.selection.select_only(t1));
        dispatch_key(&host, "cmd-r", cx);
        session.update_in(cx, |app, window, _| {
            assert!(
                app.interaction.split_flow.is_open(),
                "选中卡片后宿主转发 ⌘R 应打开分屏浮层"
            );
            assert!(
                app.focus_handle.is_focused(window),
                "宿主转发 ⌘R 后焦点应切到已展开的子项目"
            );
            assert!(
                app.workspace_state.error.is_none(),
                "打开浮层后应清子项目提示"
            );
            assert_eq!(
                app.runtime.document.nodes().len(),
                2,
                "仅开浮层不应提前建卡"
            );
        });
        host.read_with(cx, |app, _| {
            assert!(
                app.desktop_workspace.error.is_none(),
                "打开浮层后应清宿主提示"
            );
        });
    });
}
