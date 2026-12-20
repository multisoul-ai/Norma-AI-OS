//! 幕僚输入栏模型与推理强度上弹菜单的布局几何、勾选联动、长名称折行、窄栏与空态测试。

use super::composer_model_picker_tests::{
    rich_codex_catalog, setup_staff_composer_window, ScopedTestBrainDir,
};
use crate::app::brain_host::BackendCatalog;
use brain::BackendKind;
use gpui::{px, size, TestAppContext};
use ui::ThemeId;

/// 场景：验证真实 GPUI 渲染下的上弹定位、当前项勾选、模型-强度联动、隐藏强度、恢复默认与空态展示。
/// 数据构造：隔离目录 + Codex 目录（4 档模型、超长名 2 档模型、0 档模型）；1280×800 窗口。
/// 执行过程：打开模型菜单检查上弹与超长名折行 → 选模型与 xhigh → 切超长名 2 档模型验证联动复位 →
///   切 0 档模型验证隐藏强度 → 恢复默认验证回归 → 切空目录验证空态菜单。
/// 预期结果：全部上弹定位、折行、勾选、隐藏强度、默认恢复与空态正负断言均通过。
#[test]
fn composer_upward_menus_selection_linkage_default_restore_and_empty_state() {
    let dir = tempfile::tempdir().expect("isolated dir");
    let _env = ScopedTestBrainDir::set(&dir.path().join("brain"));
    let mut test = TestAppContext::single();
    let (app, cx) = setup_staff_composer_window(
        &mut test,
        dir.path(),
        BackendCatalog::Ready(rich_codex_catalog()),
    );

    let model_btn = cx
        .debug_bounds("staff-composer-model-trigger")
        .expect("默认应显示模型触发器");
    assert!(
        cx.debug_bounds("staff-composer-effort-trigger").is_some(),
        "默认模型支持强度时应显示强度触发器"
    );
    assert!(
        cx.debug_bounds("staff-composer-model-menu").is_none(),
        "初始状态上弹菜单必须关闭"
    );

    cx.simulate_click(model_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let model_menu = cx
        .debug_bounds("staff-composer-model-menu")
        .expect("点击触发器后应打开模型上弹菜单");
    assert!(
        model_menu.bottom() <= model_btn.top() + px(1.),
        "模型菜单必须向上弹出在触发器上方：menu={model_menu:?}, trigger={model_btn:?}"
    );
    assert!(
        cx.debug_bounds("staff-model-item-check-0").is_some(),
        "默认状态下第 0 项默认模型必须勾选"
    );

    let short_row = cx.debug_bounds("staff-model-item-1").expect("短名模型行");
    let long_row = cx.debug_bounds("staff-model-item-2").expect("超长名模型行");
    assert!(
        long_row.size.height > short_row.size.height + px(12.),
        "超长模型名称在紧凑菜单内必须多行折行：short={short_row:?}, long={long_row:?}"
    );
    assert!(
        long_row.right() <= model_menu.right() + px(1.),
        "超长名称行不得超出菜单右边界：row={long_row:?}, menu={model_menu:?}"
    );

    cx.simulate_click(short_row.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-composer-model-menu").is_none(),
        "选中模型后菜单应自动关闭"
    );
    app.read_with(cx, |app, cx| {
        assert_eq!(
            app.staff_model_selection(cx),
            (Some("gpt-5.4".into()), None),
            "选中第 1 项应更新模型为 gpt-5.4"
        );
    });

    let effort_btn = cx
        .debug_bounds("staff-composer-effort-trigger")
        .expect("gpt-5.4 支持强度应显示强度触发器");
    cx.simulate_click(effort_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let effort_menu = cx
        .debug_bounds("staff-composer-effort-menu")
        .expect("点击强度触发器应打开强度上弹菜单");
    assert!(
        effort_menu.bottom() <= effort_btn.top() + px(1.),
        "强度菜单必须向上弹出在触发器上方：menu={effort_menu:?}, trigger={effort_btn:?}"
    );
    let xhigh_row = cx
        .debug_bounds("staff-effort-item-4")
        .expect("xhigh 档位行");
    cx.simulate_click(xhigh_row.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert_eq!(
            app.staff_model_selection(cx),
            (Some("gpt-5.4".into()), Some("xhigh".into())),
            "选中强度后应保存 (gpt-5.4, xhigh)"
        );
    });

    let model_btn = cx
        .debug_bounds("staff-composer-model-trigger")
        .expect("model trigger");
    cx.simulate_click(model_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let long_row = cx
        .debug_bounds("staff-model-item-2")
        .expect("long model row");
    cx.simulate_click(long_row.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert_eq!(
            app.staff_model_selection(cx),
            (Some("gpt-5.4-long-preview".into()), None),
            "切到不含 xhigh 的模型时必须联动复位强度为 None"
        );
    });
    let model_btn = cx
        .debug_bounds("staff-composer-model-trigger")
        .expect("model trigger");
    let effort_btn = cx
        .debug_bounds("staff-composer-effort-trigger")
        .expect("effort trigger");
    let send_btn = cx.debug_bounds("staff-ws-send").expect("send btn");
    assert!(
        model_btn.right() <= effort_btn.left() + px(1.),
        "长模型名截断后不得覆盖右侧强度触发器：model={model_btn:?}, effort={effort_btn:?}"
    );
    assert!(
        effort_btn.right() <= send_btn.left() + px(1.),
        "长模型名触发器不得挤出发送按钮：effort={effort_btn:?}, send={send_btn:?}"
    );

    cx.simulate_click(model_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let no_effort_row = cx
        .debug_bounds("staff-model-item-3")
        .expect("no-effort row");
    cx.simulate_click(no_effort_row.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-composer-effort-trigger").is_none(),
        "当前模型不支持强度时必须隐藏强度按钮"
    );

    let model_btn = cx
        .debug_bounds("staff-composer-model-trigger")
        .expect("model trigger");
    cx.simulate_click(model_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-model-item-check-3").is_some(),
        "重开菜单时当前选中的无强度模型应带勾选"
    );
    let default_row = cx.debug_bounds("staff-model-item-0").expect("default row");
    cx.simulate_click(default_row.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert_eq!(
            app.staff_model_selection(cx),
            (None, None),
            "选择默认项必须恢复 (None, None)"
        );
    });
    assert!(
        cx.debug_bounds("staff-composer-effort-trigger").is_some(),
        "恢复默认后支持强度的默认模型应重新展示强度触发器"
    );

    app.update(cx, |app, cx| {
        app.set_brain_catalog_for_test(BackendKind::Codex, BackendCatalog::Loading);
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-composer-effort-trigger").is_none(),
        "空态无模型时必须隐藏强度触发器"
    );
    let model_btn = cx
        .debug_bounds("staff-composer-model-trigger")
        .expect("空态仍须显示模型触发器");
    cx.simulate_click(model_btn.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("staff-model-item-0").is_some(),
        "空态菜单仍须提供默认模型项"
    );
    assert!(
        cx.debug_bounds("staff-composer-model-empty").is_some(),
        "空态菜单应显示清晰的空态提示"
    );
}

/// 场景：验证窄栏（520px/760px/980px）下长模型名、多行草稿与强度按钮均不越出输入框且不遮挡发送按钮。
/// 数据构造：浅色主题下选中超长名称模型并写入 4 行草稿，依次缩窗 520px、760px、980px。
/// 执行过程：重绘生产工作空间幕僚并测量输入框、触发器、发送按钮及窄栏打开菜单的真实 bounds。
/// 预期结果：所有控件位于输入框内部、发送按钮完整可点、窄栏上弹菜单不超出窗口边界。
#[test]
fn composer_model_controls_stay_contained_in_narrow_column_and_light_theme() {
    let dir = tempfile::tempdir().expect("isolated dir");
    let _env = ScopedTestBrainDir::set(&dir.path().join("brain"));
    let mut test = TestAppContext::single();
    let (app, cx) = setup_staff_composer_window(
        &mut test,
        dir.path(),
        BackendCatalog::Ready(rich_codex_catalog()),
    );

    app.update_in(cx, |app, window, cx| {
        app.apply_theme(ThemeId::PaperBlue, cx);
        app.set_staff_model_selection(
            Some("gpt-5.4-long-preview".into()),
            Some("medium".into()),
            cx,
        );
        app.staff
            .input
            .clone()
            .expect("input")
            .update(cx, |inp, cx| {
                inp.set_value(
                    "第一行\n第二行\n第三行\n第四行：长草稿与模型菜单同屏测试",
                    window,
                    cx,
                );
            });
    });

    for width in [520., 760., 980.] {
        cx.simulate_resize(size(px(width), px(760.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let composer = cx.debug_bounds("staff-ws-composer").expect("composer");
        let model = cx
            .debug_bounds("staff-composer-model-trigger")
            .expect("model trigger");
        let effort = cx
            .debug_bounds("staff-composer-effort-trigger")
            .expect("effort trigger");
        let send = cx.debug_bounds("staff-ws-send").expect("send");
        assert!(
            model.left() >= composer.left() && model.right() <= composer.right(),
            "宽 {width}：模型触发器不得越出输入框：model={model:?}, composer={composer:?}"
        );
        assert!(
            effort.left() >= composer.left() && effort.right() <= composer.right(),
            "宽 {width}：强度触发器不得越出输入框：effort={effort:?}, composer={composer:?}"
        );
        assert!(
            send.right() <= composer.right() && send.bottom() <= composer.bottom(),
            "宽 {width}：发送按钮必须完整保留在输入框内：send={send:?}, composer={composer:?}"
        );
        assert!(
            model.right() <= send.left() + px(1.) || model.bottom() <= send.top() + px(1.),
            "宽 {width}：模型触发器不得覆盖发送按钮：model={model:?}, send={send:?}"
        );
    }

    // 1320×840 常规三栏宽窗下，+、超长模型胶囊与强度胶囊必须保持同一行，防止嵌套换行竖拆成 4 行。
    cx.simulate_resize(size(px(1320.), px(840.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let attach = cx
        .debug_bounds("staff-ws-attach-image")
        .expect("attach button");
    let model = cx
        .debug_bounds("staff-composer-model-trigger")
        .expect("wide model trigger");
    let effort = cx
        .debug_bounds("staff-composer-effort-trigger")
        .expect("wide effort trigger");
    assert!(
        (model.origin.y - attach.origin.y).abs() <= px(4.),
        "1320px 宽窗下超长模型胶囊应与 + 保持同一行：attach={attach:?}, model={model:?}"
    );
    assert!(
        (effort.origin.y - model.origin.y).abs() <= px(4.) && effort.left() >= model.right(),
        "1320px 宽窗下强度胶囊应紧贴模型胶囊右侧同行排布：model={model:?}, effort={effort:?}"
    );

    cx.simulate_resize(size(px(520.), px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let model = cx
        .debug_bounds("staff-composer-model-trigger")
        .expect("narrow model trigger");
    cx.simulate_click(model.center(), Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let menu = cx
        .debug_bounds("staff-composer-model-menu")
        .expect("narrow model menu");
    assert!(
        menu.left() >= px(0.) && menu.right() <= px(520.) && menu.top() >= px(0.),
        "窄栏上弹菜单必须完整落在窗口边界内：{menu:?}"
    );
}
