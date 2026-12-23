use brain::knowledge_map::{create_map, WorkspaceAreaCatalog};
use brain::lane::{
    map_worker_prompt::is_auto_start_eligible_simple_map, staff::workspace_system_prompt,
};
use brain::staff::policy::{authorize_workspace_staff_op, Verdict};
use norma::orchestration::brain_skill_source;
use norma::protocol::{
    BrainOp, ChartMapPayload, ExpandFogPayload, MapPatchOp, NodeActor, NodeStatus, StaffMapOp,
    StaffOp, StaffWishOp, WishOwner,
};
use std::path::Path;

fn section<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let start = text.find(from).expect("section start");
    let end = text[start..].find(to).map_or(text.len(), |at| start + at);
    &text[start..end]
}

/// 把幕僚收到的输入框改版示例交给实际建图入口。布局、附件和验证共用一个
/// AI 成果，唯一的用户验收依赖它。小图可参与直启判定，示例本身不授予批准。
#[test]
fn wayfinder_example_charts_one_outcome_with_acceptance() {
    let prompt = workspace_system_prompt(Path::new("/app/norma"));
    let payload: ChartMapPayload = prompt
        .lines()
        .find_map(|line| serde_json::from_str(line).ok())
        .expect("应向幕僚展示可直接用于 map create 的极简图 JSON");
    let catalog = WorkspaceAreaCatalog::from_pairs([("a1", "Alpha")]);
    let (map, _) = create_map("m", "w", payload, &catalog, 1, None).expect("示例应可建图");
    let [result, acceptance] = map.nodes.as_slice() else {
        panic!("只应有一个成果和一个终点，不单列验证")
    };
    assert!(
        is_auto_start_eligible_simple_map(&map),
        "仅一个就绪 AI 成果"
    );
    assert_eq!(result.area_id.as_deref(), Some("a1"), "保留项目范围");
    assert!(!map.execution_approved, "极简图也要遵守宿主授权");
    assert!(
        result.question_or_goal.contains("附件") && result.question_or_goal.contains("截图"),
        "验收条件和证据应留在同一成果里"
    );
    assert_eq!(acceptance.id, map.destination_id, "最后由用户验收");
    assert_eq!(acceptance.actor, NodeActor::Hitl, "AI 不得代验收");
    assert_eq!(
        acceptance.blocked_by,
        [result.id.as_str()],
        "成果完成后才能验收"
    );
}

/// 比对常驻提示和实际托管的英文指引，防止按工序拆图、把清单塞进节点说明、跳过小图或逐节点派人。
#[test]
fn wayfinder_keeps_execution_steps_in_the_worker() {
    let bin = Path::new("/app/norma");
    let prompt = workspace_system_prompt(bin);
    let skill = brain_skill_source(bin);
    let rules = section(&skill, "### Wayfinder", "### Staff Commands");
    for phrase in [
        "独立验收",
        "改变后续路线",
        "执行流",
        "question_or_goal` 用一句话",
        "category=fog",
    ] {
        assert!(
            prompt.contains(phrase),
            "幕僚须区分成果、决策和执行过程，缺少 {phrase}"
        );
    }
    assert!(
        !prompt.contains("调研/原型/实现/测试节点"),
        "不要把工序列为默认节点"
    );
    for phrase in [
        "one AI outcome",
        "execution trace",
        "one sentence",
        "one ACP Worker",
        "map worker start",
        "execution_approved=false",
    ] {
        assert!(rules.contains(phrase), "托管指引缺少 {phrase}");
    }
    for stale in ["Skip map creation", "spawn multiple Workers", "task assign"] {
        assert!(
            !rules.contains(stale),
            "托管指引仍在诱导逐节点派发或跳过小图 {stale}"
        );
    }
}

/// 场景：托管给模型的 norma-brain skill 必须与工作空间常驻幕僚的白名单完全一致，并清理旧版冲突指令。
/// 数据构造：由 `authorize_workspace_staff_op` 判定的放行命令与禁用命令。
/// 预期结果：
///   - 正断言：所有新工作空间命令（projects/wish/map/task assign/propose/history/report）均被放行且写入 Staff 段；
///   - 负断言：禁用命令（decide/answer/task phase/task archive/limit_reached/never modify files/exactly one task）不得出现在 Staff 段。
#[test]
fn staff_section_lists_exactly_the_commands_staff_may_run() {
    let text = brain_skill_source(Path::new("/app/norma"));
    let staff = section(&text, "## Staff", "## Brain");
    let allowed = [
        ("`projects`", BrainOp::Projects),
        ("`agents ", BrainOp::Agents),
        ("`approvals ", BrainOp::Approvals),
        ("`questions ", BrainOp::Questions),
        (
            "`wish list`",
            BrainOp::Wish {
                op: StaffWishOp::List,
            },
        ),
        (
            "`wish create ",
            BrainOp::Wish {
                op: StaffWishOp::Create {
                    owner: WishOwner::Agent,
                    title: "t".into(),
                    area_id: None,
                    note: None,
                },
            },
        ),
        (
            "`wish update ",
            BrainOp::Wish {
                op: StaffWishOp::Update {
                    wish_id: "w1".into(),
                    title: Some("t".into()),
                    note: None,
                    area_id: None,
                },
            },
        ),
        (
            "`map get ",
            BrainOp::Map {
                op: StaffMapOp::Get { id: "m1".into() },
            },
        ),
        (
            "`map create ",
            BrainOp::Map {
                op: StaffMapOp::Create {
                    wish_id: "w1".into(),
                    payload: ChartMapPayload {
                        area_id: None,
                        destination_summary: "done".into(),
                        notes: String::new(),
                        nodes: vec![],
                    },
                },
            },
        ),
        (
            "`map patch ",
            BrainOp::Map {
                op: StaffMapOp::Patch {
                    map_id: "m1".into(),
                    expected_revision: 1,
                    ops: vec![MapPatchOp::SetNotes { notes: "n".into() }],
                },
            },
        ),
        (
            "`map expand-fog ",
            BrainOp::Map {
                op: StaffMapOp::ExpandFog {
                    map_id: "m1".into(),
                    expected_revision: 1,
                    fog_node_id: "fog".into(),
                    payload: ExpandFogPayload {
                        nodes: vec![],
                        exit_node_ids: vec![],
                        resolution_summary: None,
                    },
                },
            },
        ),
        (
            "`map set-node-status ",
            BrainOp::Map {
                op: StaffMapOp::SetNodeStatus {
                    map_id: "m1".into(),
                    expected_revision: 1,
                    node_id: "n1".into(),
                    status: NodeStatus::Done,
                    summary: None,
                    artifact_refs: vec![],
                    reason: None,
                },
            },
        ),
        (
            "`history ",
            BrainOp::History {
                agent: "a".into(),
                last: None,
                grep: None,
                worker: None,
                area_id: None,
            },
        ),
        (
            "`propose ",
            BrainOp::Propose {
                agent: "a".into(),
                title: "t".into(),
                task: "x".into(),
                why: "w".into(),
            },
        ),
        (
            "`task propose ",
            BrainOp::Task {
                op: StaffOp::Propose {
                    task_id: String::new(),
                    agent: "s".into(),
                    title: "t".into(),
                    prompt: "p".into(),
                    why: "w".into(),
                    model: None,
                    area_id: Some("a1".into()),
                    map_ref: None,
                    replaces: None,
                },
            },
        ),
        (
            "`task assign ",
            BrainOp::Task {
                op: StaffOp::Assign {
                    task_id: String::new(),
                    agent: "s".into(),
                    title: "t".into(),
                    prompt: "p".into(),
                    why: "w".into(),
                    model: None,
                    owner_of: None,
                    owner_of_proposal: None,
                    worker: None,
                    area_id: Some("a1".into()),
                    map_ref: None,
                    replaces: None,
                },
            },
        ),
    ];
    for (written, op) in &allowed {
        assert_eq!(
            authorize_workspace_staff_op(op),
            Verdict::Allow,
            "workspace staff must allow {op:?}"
        );
        assert!(
            staff.contains(written),
            "staff section must document {written}"
        );
    }
    for written in ["`report ", "`propose-answer ", "`context "] {
        assert!(
            staff.contains(written),
            "staff section must document {written}"
        );
    }
    for denied in [
        "`decide ",
        "`answer ",
        "`assign ",
        "`task create",
        "`task list",
        "`task message",
        "`task reply",
        "`task phase",
        "`task archive",
        "limit_reached",
        "never modify files",
        "exactly one task",
        "single non-chained read-only",
        "read-only inspection commands",
        "Never chain commands",
    ] {
        assert!(
            !staff.contains(denied),
            "staff must not contain deprecated or denied item {denied}"
        );
    }
    assert!(
        !text.contains("Never chain commands"),
        "hosted norma-brain skill must not keep obsolete non-chaining restriction"
    );
    let brain = section(&text, "## Brain", "## Approval");
    assert!(
        brain.contains("`answer ") && brain.contains("`assign "),
        "check: brain.contains('`answer ') && brain.contains('`ass"
    );
    assert!(
        section(&text, "## Approval", "\u{0}").contains("`decide "),
        "check: section(&text, '## Approval', 'u(0)').contains('`"
    );
}
