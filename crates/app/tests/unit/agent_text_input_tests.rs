use super::{field_index, native_input, AgentDefinitionField, AgentFieldInputState, FieldInput};
use crate::app::MultisoulApp;
use gpui::{
    div, prelude::*, px, size, AppContext, Context, Entity, Render, TestAppContext, Window,
};
use std::{cell::RefCell, rc::Rc};
use ui::component::input::InputEvent;

struct Harness {
    host: Entity<MultisoulApp>,
    field: AgentDefinitionField,
    captured: Rc<RefCell<Option<FieldInput>>>,
}

impl Render for Harness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = self.field;
        let (editor, input) = self.host.update(cx, |app, cx| {
            let (editor, _) = native_input(&app.agent_definitions, field, 120.0, window, cx);
            let input = window
                .use_keyed_state::<AgentFieldInputState>(
                    ("settings-agent-native-input", field_index(field)),
                    cx,
                    |_, _| panic!("native_input 应已注册 keyed state"),
                )
                .read(cx)
                .input
                .clone();
            (editor, input)
        });
        *self.captured.borrow_mut() = Some(input);
        div().size_full().child(editor)
    }
}

/// 场景：升级 `TextareaState`/`InputState` 后，在真实渲染阶段调用 `native_input` 必须为
/// `WorkflowDescription` 构造 `TextareaState`（保留多行且回车不提交），为 `Name` 构造 `InputState`
/// （回车提交），并通过 `cx.subscribe` 将 `replace_all` 与 `PressEnter` 真实同步到 `AgentDefinitionsState`。
///
/// 数据构造：隔离数据库宿主；多行工作流描述 `"step 1\nstep 2"`，单行名称 `"Reviewer"`。
///
/// 执行过程：
///   1. 通过 `Harness::render` + `window.draw` 在真实渲染阶段为 `WorkflowDescription` 构造 `native_input`。
///   2. 断言其为 `FieldInput::Multi(TextareaState)`，调用 `replace_all("step 1\nstep 2")` 并派发 `PressEnter`。
///   3. 切换 `Harness.field` 为 `Name` 重绘，断言其为 `FieldInput::Single(InputState)`，写入 `"Reviewer"` 并派发 `PressEnter`。
///
/// 预期结果：
///   - 正断言：`WorkflowDescription` 为 `FieldInput::Multi`，回车后 `is_editing == true` 且 `edit_buffer == "step 1\nstep 2"`。
///   - 正断言：`Name` 为 `FieldInput::Single`，回车后退出编辑态且 `draft().name == "Reviewer"`。
///   - 负断言：`WorkflowDescription` 不得退化为 `InputState` 或丢弃换行；`Name` 回车后不得继续停留在编辑态。
#[test]
fn agent_workflow_textarea_keeps_multiline_and_does_not_commit_on_enter() {
    let dir = tempfile::tempdir().expect("创建隔离目录");
    let paths = storage::DatabasePaths::isolated_test(dir.path());
    let store = storage::AppStore::initialize(&paths).expect("初始化存储");
    let mut test = TestAppContext::single();
    let captured: Rc<RefCell<Option<FieldInput>>> = Rc::new(RefCell::new(None));
    let mut host = None;
    let mut harness = None;
    let (_, cx) = test.add_window_view(|window, cx| {
        let app = cx.new(|cx| MultisoulApp::new_with_database_context(cx, paths, store));
        let view = cx.new(|_| Harness {
            host: app.clone(),
            field: AgentDefinitionField::WorkflowDescription,
            captured: captured.clone(),
        });
        host = Some(app);
        harness = Some(view.clone());
        ui::component::Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(1280.0), px(800.0)));
    let host = host.expect("应创建宿主");
    let harness = harness.expect("应创建渲染夹具");
    let multiline = "step 1\nstep 2";

    host.update(cx, |app, _| {
        app.agent_definitions
            .begin_edit(AgentDefinitionField::WorkflowDescription);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let FieldInput::Multi(textarea) = captured
        .borrow()
        .clone()
        .expect("应捕获 WorkflowDescription 控件")
    else {
        panic!("WorkflowDescription 必须构造真实 TextareaState（FieldInput::Multi）");
    };
    textarea.update_in(cx, |input, window, cx| {
        input.replace_all(multiline, window, cx);
        cx.emit(InputEvent::PressEnter {
            secondary: false,
            shift: false,
        });
    });
    cx.run_until_parked();
    host.read_with(cx, |app, cx| {
        assert_eq!(
            textarea.read(cx).value().as_ref(),
            multiline,
            "真实 TextareaState 必须保留多行换行符"
        );
        assert!(
            app.agent_definitions
                .is_editing(AgentDefinitionField::WorkflowDescription),
            "WorkflowDescription 多行输入框按 Enter 不得退出编辑态"
        );
        assert_eq!(
            app.agent_definitions.edit_buffer(),
            multiline,
            "cx.subscribe 必须把 replace_all 后的多行文本同步到 edit_buffer"
        );
        assert_ne!(
            app.agent_definitions.edit_buffer(),
            "step 1step 2",
            "WorkflowDescription 不得把换行压成单行"
        );
    });

    host.update(cx, |app, _| {
        app.agent_definitions.begin_edit(AgentDefinitionField::Name);
    });
    harness.update(cx, |view, cx| {
        view.field = AgentDefinitionField::Name;
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let FieldInput::Single(single) = captured.borrow().clone().expect("应捕获 Name 控件")
    else {
        panic!("Name 必须构造真实 InputState（FieldInput::Single）");
    };
    single.update_in(cx, |input, window, cx| {
        input.replace_all("Reviewer", window, cx);
        cx.emit(InputEvent::PressEnter {
            secondary: false,
            shift: false,
        });
    });
    cx.run_until_parked();
    host.read_with(cx, |app, _| {
        assert!(
            !app.agent_definitions.is_editing(AgentDefinitionField::Name),
            "Name 单行输入框按 Enter 必须提交并退出编辑态"
        );
        assert_eq!(
            app.agent_definitions.draft().name,
            "Reviewer",
            "Name 提交后应写入草稿名称"
        );
    });
}
