//! 幕僚输入栏模型与推理强度上弹菜单的键盘导航、Esc 优先级、点外关闭、焦点返回与状态保留测试。

use super::composer_model_picker::state::ComposerPickerKind;
use super::composer_model_picker_tests::{
    rich_codex_catalog, setup_staff_composer_window, ScopedTestBrainDir,
};
use crate::app::brain_host::BackendCatalog;
use gpui::{point, px, Focusable, MouseButton, TestAppContext};
use norma::protocol::{
    ReplyStatus, ReplyTrigger, StaffReply, Wish, WishCreator, WishOwner, WishStatus,
};

/// 场景：验证键盘开合、上下移动、Enter 确认、Esc 取消（不误退全屏）、点外关闭、焦点返回，
/// 以及全程完整保留多行草稿、图片附件、关联愿望和进行中回复。
/// 数据构造：隔离目录 + Codex 目录；全屏开启；两行草稿 + 1 张图片 + 1 条关联愿望 + 1 条流式回复。
/// 执行过程：聚焦触发器 → Down 开菜单与浏览 → Esc 取消 → Enter 确认选择 → Space 打开并点击外部关闭。
/// 预期结果：键盘、Esc 优先级、点外关闭、焦点返回及草稿/附件/愿望/回复保留全部通过。
#[test]
fn composer_menu_keyboard_escape_outside_click_focus_return_and_preserves_state() {
    let dir = tempfile::tempdir().expect("isolated dir");
    let _env = ScopedTestBrainDir::set(&dir.path().join("brain"));
    let mut test = TestAppContext::single();
    let (app, cx) = setup_staff_composer_window(
        &mut test,
        dir.path(),
        BackendCatalog::Ready(rich_codex_catalog()),
    );

    app.update_in(cx, |app, window, cx| {
        app.staff.fullscreen = true;
        let input = app.staff.input.clone().expect("input");
        input.update(cx, |inp, cx| {
            inp.set_value("草稿第一行\n草稿第二行：保留完整内容", window, cx);
        });
        app.staff.images_key = app.current_staff_image_key();
        app.staff.images = vec!["draft-shot.png".into()];
        app.staff.ws.wishes.push(Wish {
            id: "w-keep".into(),
            title: "保留愿望".into(),
            note: None,
            owner: WishOwner::Agent,
            created_by: WishCreator::User,
            area_id: None,
            project_name_snapshot: None,
            status: WishStatus::Open,
            previous_status: None,
            map_id: None,
            created_at_ms: 1,
            updated_at_ms: 1,
        });
        app.staff.ws.attached_wish_id = Some("w-keep".into());
        app.staff.ws.generating = true;
        let mut reply = StaffReply::new(1, ReplyTrigger::User);
        reply.push_text("正在流式输出的回复内容");
        app.staff.ws.streaming_reply = Some(reply);
        app.staff.ws.sync_list_count();
        app.staff
            .model_picker
            .model_trigger_focus
            .as_ref()
            .expect("model focus")
            .focus(window, cx);
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.staff.model_picker.open,
            Some(ComposerPickerKind::Model),
            "Down 打开模型菜单"
        );
        assert_eq!(
            app.staff.model_picker.highlighted,
            Some(0),
            "初始高亮应在当前勾选的第 0 项"
        );
    });

    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    app.read_with(cx, |app, cx| {
        assert_eq!(
            app.staff.model_picker.highlighted,
            Some(1),
            "Down 后高亮移到第 1 项"
        );
        assert_eq!(
            app.staff_model_selection(cx),
            (None, None),
            "键盘浏览不得修改已选值"
        );
    });

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.update_in(cx, |app, window, cx| {
        assert_eq!(app.staff.model_picker.open, None, "Escape 必须关闭菜单");
        assert!(
            app.staff.fullscreen,
            "菜单打开时 Escape 只关菜单，不得误退全屏"
        );
        assert_eq!(
            app.staff_model_selection(cx),
            (None, None),
            "Escape 取消不得改变设置"
        );
        assert!(
            app.staff
                .model_picker
                .model_trigger_focus
                .as_ref()
                .expect("focus")
                .is_focused(window),
            "Escape 关闭后焦点必须返回触发器"
        );
    });

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.update_in(cx, |app, window, cx| {
        assert_eq!(
            app.staff.model_picker.open, None,
            "连续 Down+Enter 确认后菜单应关闭"
        );
        assert_eq!(
            app.staff_model_selection(cx),
            (Some("gpt-5.4".into()), None),
            "Enter 提交 gpt-5.4"
        );
        assert!(
            app.staff
                .model_picker
                .model_trigger_focus
                .as_ref()
                .expect("focus")
                .is_focused(window),
            "键盘确认后焦点必须返回触发器"
        );
    });

    // 输入框聚焦状态下鼠标点击触发器，按 Escape 关闭后焦点必须返回输入框，不中断打字。
    app.update_in(cx, |app, window, cx| {
        app.staff
            .input
            .as_ref()
            .expect("input")
            .focus_handle(cx)
            .focus(window, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let model_btn = cx
        .debug_bounds("staff-composer-model-trigger")
        .expect("model trigger");
    cx.simulate_click(model_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-composer-model-menu").is_some(),
        "输入框打字中途鼠标点击应展开菜单"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.update_in(cx, |app, window, cx| {
        assert_eq!(app.staff.model_picker.open, None, "Escape 应关闭菜单");
        assert!(
            app.staff
                .input
                .as_ref()
                .expect("input")
                .focus_handle(cx)
                .is_focused(window),
            "从输入框用鼠标打开菜单并关闭后，焦点必须返回输入框"
        );
    });

    // 从输入框点击打开 Model 菜单后，不关闭直接点击 Effort 触发器切换菜单，按 Esc 关闭仍须返回输入框焦点。
    cx.simulate_click(model_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-composer-model-menu").is_some(),
        "点击模型触发器应展开模型菜单"
    );
    let effort_btn = cx
        .debug_bounds("staff-composer-effort-trigger")
        .expect("effort trigger");
    cx.simulate_click(effort_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-composer-effort-menu").is_some(),
        "直接从模型菜单点击强度触发器应切换到强度菜单"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.update_in(cx, |app, window, cx| {
        assert_eq!(app.staff.model_picker.open, None, "Escape 应关闭强度菜单");
        assert!(
            app.staff
                .input
                .as_ref()
                .expect("input")
                .focus_handle(cx)
                .is_focused(window),
            "从输入框经 Model 直接切换 Effort 菜单再按 Escape，焦点仍须返回输入框"
        );
    });

    app.update_in(cx, |app, window, cx| {
        app.staff
            .model_picker
            .model_trigger_focus
            .as_ref()
            .expect("focus")
            .focus(window, cx);
    });
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-composer-model-menu").is_some(),
        "Space 应再次打开菜单"
    );
    cx.simulate_mouse_down(
        point(px(20.), px(20.)),
        MouseButton::Left,
        Default::default(),
    );
    cx.simulate_mouse_up(
        point(px(20.), px(20.)),
        MouseButton::Left,
        Default::default(),
    );
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-composer-model-menu").is_none(),
        "点击外部必须关闭菜单"
    );

    app.read_with(cx, |app, cx| {
        assert_eq!(
            app.staff_model_selection(cx),
            (Some("gpt-5.4".into()), None),
            "点外关闭不改设置"
        );
        assert_eq!(
            app.staff
                .input
                .as_ref()
                .expect("input")
                .read(cx)
                .value()
                .as_ref(),
            "草稿第一行\n草稿第二行：保留完整内容",
            "必须保留多行草稿"
        );
        assert_eq!(
            app.current_staff_images(),
            &["draft-shot.png".to_owned()],
            "必须保留图片附件"
        );
        assert_eq!(
            app.staff.ws.attached_wish_id.as_deref(),
            Some("w-keep"),
            "必须保留关联愿望"
        );
        let reply = app
            .staff
            .ws
            .streaming_reply
            .as_ref()
            .expect("当前流式回复不得丢失");
        assert_eq!(reply.status, ReplyStatus::Running, "当前回复仍保持运行状态");
        assert!(app.staff.ws.generating, "切选模型不得打断当前生成回合");
    });

    // 退出幕僚模式时自动收口残留菜单状态。
    app.update_in(cx, |app, window, cx| {
        app.open_staff_model_menu(ComposerPickerKind::Model, true, window, cx);
        assert_eq!(app.staff.model_picker.open, Some(ComposerPickerKind::Model));
        app.set_staff_mode(false, window, cx);
        assert_eq!(
            app.staff.model_picker.open, None,
            "退出幕僚模式必须关闭残留上弹菜单"
        );
    });
}

/// 760×520 时保留左栏和项目筛选条。生成中关联愿望，加两张 120px 图与超过七行的草稿，
/// 项目长名不能挤掉“显示全部”。发送和停止要留在中栏内，且不能遮住正文。回到空会话后收起放不下的欢迎标题。
#[test]
fn composer_short_window_keeps_actions_below_filtered_wish_draft() {
    let dir = tempfile::tempdir().expect("isolated dir");
    let _env = ScopedTestBrainDir::set(&dir.path().join("brain"));
    let mut test = TestAppContext::single();
    let (app, cx) = setup_staff_composer_window(
        &mut test,
        dir.path(),
        BackendCatalog::Ready(rich_codex_catalog()),
    );
    let image = super::content_layout_tests::portrait_path(dir.path());
    app.update_in(cx, |app, window, cx| {
        app.staff.ws.project_pulse_filter =
            Some("Atlas Desktop and Mobile Synchronization Preview".into());
        app.staff.ws.wishes.push(Wish {
            id: "w1".into(),
            title: "Review the release checklist".into(),
            note: None,
            owner: WishOwner::Agent,
            created_by: WishCreator::User,
            area_id: None,
            project_name_snapshot: None,
            status: WishStatus::Open,
            previous_status: None,
            map_id: None,
            created_at_ms: 1,
            updated_at_ms: 1,
        });
        app.staff.ws.attached_wish_id = Some("w1".into());
        app.staff.ws.generating = true;
        app.staff.ws.streaming_reply = Some(StaffReply::new(1, ReplyTrigger::User));
        app.set_staff_model_selection(
            Some("gpt-5.4-long-preview".into()),
            Some("medium".into()),
            cx,
        );
        app.staff.images_key = app.current_staff_image_key();
        app.staff.images = vec![image; 2];
        app.staff
            .input
            .clone()
            .expect("input")
            .update(cx, |input, cx| {
                input.set_value("Review this screenshot\n".repeat(10), window, cx);
            });
        cx.notify();
    });
    cx.simulate_resize(gpui::size(px(760.), px(520.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let chat = cx.debug_bounds("staff-workspace-chat").expect("中栏");
    let clear = cx.debug_bounds("staff-lens-clear").expect("显示全部");
    assert!(
        clear.right() < chat.right() && clear.left() > chat.left(),
        "筛选说明较长时，显示全部按钮应完整保留在中栏内 {clear:?} {chat:?}"
    );
    let editor = cx.debug_bounds("staff-composer-editor").expect("正文");
    let chip = cx
        .debug_bounds("staff-clear-attached-wish")
        .expect("关联愿望");
    assert!(chip.bottom() <= editor.top(), "愿望标签不得覆盖输入文字");
    for id in ["staff-ws-send", "staff-ws-stop"] {
        let button = cx.debug_bounds(id).expect("操作键");
        assert!(
            button.top() >= editor.bottom() && button.bottom() < chat.bottom(),
            "{id} 应在正文下方且未被中栏裁切 {button:?} {editor:?} {chat:?}"
        );
    }
    app.update(cx, |app, cx| {
        app.staff.ws.generating = false;
        app.staff.ws.streaming_reply = None;
        app.staff.ws.attached_wish_id = None;
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-welcome").is_none(),
        "矮窗筛选条和双图长稿之间不应露出半行欢迎标题"
    );
}
