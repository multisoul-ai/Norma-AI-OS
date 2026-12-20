use brain::staff::policy::{authorize_workspace_staff_op, Verdict};
use norma::orchestration::brain_skill_source;
use norma::protocol::{
    BrainOp, ChartMapPayload, ExpandFogPayload, MapPatchOp, NodeStatus, StaffMapOp, StaffOp,
    StaffWishOp, WishOwner,
};
use std::path::Path;

fn section<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let start = text.find(from).expect("section start");
    let end = text[start..].find(to).map_or(text.len(), |at| start + at);
    &text[start..end]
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
    ] {
        assert!(
            !staff.contains(denied),
            "staff must not contain deprecated or denied item {denied}"
        );
    }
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
