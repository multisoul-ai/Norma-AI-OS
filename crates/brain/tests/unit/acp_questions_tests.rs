use super::*;
use crate::acp::wire::Connection;

/// 场景：三种真实适配器的原生form保持题目与选项，自定义入口不重复。
/// 数据构造：已抓取的Claude/Codex/OpenCode请求；执行：解析params；预期：一题、两个有说明的选项并允许自定义。
#[test]
fn captured_native_forms_preserve_question_semantics() {
    for fixture in [
        include_str!("../fixtures/staff/claude-question.json"),
        include_str!("../fixtures/staff/codex-question.json"),
        include_str!("../fixtures/staff/opencode-question.json"),
    ] {
        let value: Value = serde_json::from_str(fixture).expect("fixture JSON");
        let items = parse_form(&value["params"]).expect("native form");
        assert_eq!(items.len(), 1, "伴随自定义字段不能变成第二题");
        assert_eq!(
            items[0].prompt, "Which interface theme do you prefer?",
            "保留完整题目而非短标题"
        );
        assert_eq!(items[0].options.len(), 2, "自定义入口不能重复成为选项");
        assert!(
            items[0].allow_custom && !items[0].multiple && !items[0].secret,
            "单选及自定义语义准确"
        );
        assert!(
            items[0]
                .options
                .iter()
                .all(|option| option.description.is_some()),
            "选项说明保留"
        );
    }
}

/// 场景：普通MCP授权form不能成为提问卡；构造带token字段的form；执行解析；预期拒绝识别。
#[test]
fn generic_elicitation_is_not_a_staff_question() {
    let params = json!({"mode":"form","toolCallId":"mcp-login","message":"Authorize",
        "requestedSchema":{"properties":{"token":{"type":"string","title":"Token"}}}});
    assert!(parse_form(&params).is_none(), "不接入权限或未知MCP表单");
}

/// 场景：OpenCode 一次提两题，第二题多选；自定义伴随字段不能被当成第三、四题。
/// 数据构造：OpenCode 2.1.3 真实抓包；执行：解析表单；预期：保留顺序、多选和自定义语义。
#[test]
fn opencode_multiple_questions_preserve_order_and_selection_modes() {
    let value: Value =
        serde_json::from_str(include_str!("../fixtures/staff/opencode-multiple.json"))
            .expect("captured multiple form");
    let items = parse_form(&value["params"]).expect("native OpenCode form");
    assert_eq!(items.len(), 2, "只包含两道题，不包含自定义伴随字段");
    assert_eq!(items[0].key, "q0", "第一题按原始序号排列");
    assert_eq!(items[1].key, "q1", "第二题按原始序号排列");
    assert!(
        !items[0].multiple && items[1].multiple,
        "单选和多选保持独立"
    );
    assert!(
        items.iter().all(|item| item.allow_custom),
        "两题都支持自定义答案"
    );
    assert_eq!(items[1].options.len(), 2, "多选有两个真实选项");
    assert_eq!(items[1].options[0].label, "Unit", "保留多选选项内容");
}

/// 场景：到期或会话结束都必须收口待答卡，不能留下永久需要你。
/// 数据构造：持久任务和真实stdio连接，打开一题后将内部单调时钟截止点推进到现在。
/// 执行过程：分别执行超时poll及会话结束poll；预期：卡片TimedOut、无挂起请求、迟到回答不生效。
#[test]
fn expiration_and_session_end_settle_durable_cards() {
    for expired in [true, false] {
        let root = tempfile::tempdir().expect("root");
        let store = Arc::new(TaskStore::new(root.path().to_owned()));
        store
            .create(norma::protocol::Task::new("t", "w", "p", "Theme"))
            .expect("create");
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut host = QuestionHost::new(
            store.clone(),
            BrainScope {
                workspace_id: "w".into(),
                route_id: "r".into(),
            },
            "t".into(),
            1,
            tx,
        );
        let value: Value =
            serde_json::from_str(include_str!("../fixtures/staff/claude-question.json"))
                .expect("fixture");
        assert!(
            host.open(&json!(42), &value["params"]).expect("open"),
            "真实请求必须打开"
        );
        assert!(host.waiting(), "回答前保留挂起请求");
        if expired {
            host.pending[0].deadline = Instant::now();
        }
        let mut conn = Connection::spawn(
            std::path::Path::new("/bin/cat"),
            &[],
            root.path(),
            &[],
            crate::backend::BackendKind::OpenCode,
        )
        .expect("stdio");
        host.poll(&mut conn, !expired).expect("settle");
        assert!(!host.waiting(), "收口后没有悬挂请求");
        let task = store.get("w", "t").expect("task");
        let question = &task.questions[0];
        assert_eq!(
            question.state,
            StaffQuestionState::TimedOut,
            "状态必须持久化为超时"
        );
        let (_, claimed) = store
            .resolve_question("w", "t", &question.id, StaffQuestionState::Answered, &[])
            .expect("late");
        assert!(!claimed, "终态拒绝迟到回答");
    }
}

/// 场景：Codex无选项的自由输入允许isOther=false，密码题同样需要能输入。
/// 数据构造：安装版适配器产生的无oneOf string字段，分别secret=false/true。
/// 执行：解析原生form；预期：题目被接收、可自由填写，secret语义保留而非返回unsupported。
#[test]
fn codex_text_only_questions_allow_input_without_is_other() {
    for secret in [false, true] {
        let params = json!({"mode":"form","toolCallId":"native-input","requestedSchema":{"properties":{
            "name":{"type":"string","title":"Build name?","_meta":{"codex":{"isOther":false,"isSecret":secret}}}
        }}});
        let items = parse_form(&params).expect("native text input");
        assert!(items[0].allow_custom, "无选项题必须有输入路径");
        assert!(items[0].options.is_empty(), "不能凭空制造选项");
        assert_eq!(items[0].secret, secret, "密码属性不能丢失");
    }
}

/// 场景：Antigravity CLI 1.6.1 的原生 ask_question 表单使用 `q1` / `q1_other` 及多选 `q2` / `q2_other`。
/// 数据构造：从真实 `agy acp` 抓取的单题与多题（含多选）elicitation/create 请求。
/// 执行过程：分别调用 parse_form。
/// 预期结果：
///   - 正断言：单题保留题目、选项与 allow_custom=true；多题保留顺序、单/多选语义与各自 allow_custom=true
///   - 负断言：`q1_other`、`q2_other` 伴随字段不能被解析成额外题目
#[test]
fn antigravity_native_forms_recognize_other_fields_and_multi_select() {
    let single: Value =
        serde_json::from_str(include_str!("../fixtures/staff/antigravity-question.json"))
            .expect("antigravity single fixture");
    let items = parse_form(&single["params"]).expect("antigravity single form");
    assert_eq!(items.len(), 1, "q1_other 不能变成第二道题");
    assert_eq!(items[0].key, "q1", "保留原始键 q1");
    assert_eq!(
        items[0].prompt, "Which interface theme do you prefer?",
        "单题应取 field.title 作为题目"
    );
    assert_eq!(items[0].options.len(), 2, "应解析出两个选项");
    assert!(
        items[0].allow_custom && !items[0].multiple && !items[0].secret,
        "q1_other 存在时应开启 allow_custom 且保持单选"
    );

    let multi: Value =
        serde_json::from_str(include_str!("../fixtures/staff/antigravity-multiple.json"))
            .expect("antigravity multi fixture");
    let items = parse_form(&multi["params"]).expect("antigravity multi form");
    assert_eq!(items.len(), 2, "多题只包含 q1 和 q2，不含 *_other");
    assert_eq!(items[0].key, "q1", "第一题应为 q1");
    assert_eq!(items[1].key, "q2", "第二题应为 q2");
    assert!(
        !items[0].multiple && items[1].multiple,
        "第一题单选、第二题多选语义准确"
    );
    assert!(
        items.iter().all(|item| item.allow_custom),
        "两题均有 *_other 伴随字段，应都允许自定义"
    );
    assert_eq!(items[1].options.len(), 3, "多选题应有三个选项");
    assert_eq!(items[1].options[0].label, "Auth", "保留多选选项标签");

    // 无选项自由文本题、空 description 回落 title、以及混合未知键的通用 MCP 表单边界。
    let free_text = json!({
        "mode": "form",
        "toolCallId": "call_free",
        "requestedSchema": {
            "properties": {
                "q1": {"type": "string", "title": "Branch name?", "description": ""}
            }
        }
    });
    let parsed = parse_form(&free_text).expect("无选项自由文本题应被接受");
    assert_eq!(
        parsed[0].prompt, "Branch name?",
        "空 description 应回落到 title"
    );
    assert!(parsed[0].allow_custom, "无选项 string 题应允许自由输入");

    let mixed_mcp = json!({
        "mode": "form",
        "toolCallId": "mcp_mixed",
        "requestedSchema": {
            "properties": {
                "q1": {"type": "string", "title": "Env", "oneOf": [{"const": "prod", "title": "Prod"}]},
                "api_token": {"type": "string", "title": "API Token"}
            }
        }
    });
    assert!(
        parse_form(&mixed_mcp).is_none(),
        "含未知非伴随字段的 MCP 表单不得误识别为幕僚提问卡"
    );
    assert!(
        native_index("q+1").is_none(),
        "带正号的 q+1 不是合法的原生问题键"
    );
}
