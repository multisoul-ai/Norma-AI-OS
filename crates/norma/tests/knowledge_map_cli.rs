use norma::cli::parse_command_from;
use norma::protocol::{
    BrainOp, MapNodeCategory, MapNodeRef, MapPatchOp, NodeActor, NodeStatus, ProjectQueryKind,
    StaffMapOp, StaffOp, StaffWishOp, WishOwner,
};

/// 场景：幕僚通过 CLI 查询工作空间项目、按 `--project` 查询 Agent/审批/问题，以及按 `--worker` 查历史。
/// 数据构造：分别构造 `projects`、`agents --project area-a`、`history --worker disp-1`。
/// 执行过程：调用 `parse_command_from` 解析命令行参数。
/// 预期结果：生成对应的 `BrainOp::Projects`、`BrainOp::ProjectQuery` 与带 `worker` 的 `BrainOp::History`。
#[test]
fn workspace_project_and_worker_history_commands_parse() {
    let projects = parse_command_from(["norma", "brain", "projects"]).expect("projects");
    assert_eq!(
        projects.brain_op(),
        Some(&BrainOp::Projects),
        "norma brain projects 应解析为 BrainOp::Projects"
    );

    let scoped = parse_command_from(["norma", "brain", "agents", "--project", "area-a"])
        .expect("scoped agents");
    assert_eq!(
        scoped.brain_op(),
        Some(&BrainOp::ProjectQuery {
            area_id: "area-a".into(),
            kind: ProjectQueryKind::Agents,
        }),
        "--project area-a 应解析为定向 ProjectQuery"
    );

    let history = parse_command_from([
        "norma", "brain", "history", "--worker", "disp-9", "--last", "4",
    ])
    .expect("worker history");
    assert!(
        matches!(
            history.brain_op(),
            Some(BrainOp::History {
                worker: Some(worker),
                last: Some(4),
                ..
            }) if worker == "disp-9"
        ),
        "history --worker 应允许省略 agent 名并携带 dispatch_id"
    );
}

/// 场景：幕僚通过 CLI 创建和更新愿望，并支持 `--project multi` 设为多项目。
/// 数据构造：`wish create --owner me` 与 `wish update w-1 --project multi`。
/// 执行过程：调用 `parse_command_from`。
/// 预期结果：准确映射到 `StaffWishOp::Create` 与 `StaffWishOp::Update { area_id: Some(None) }`。
#[test]
fn wish_cli_commands_parse_owner_and_multi_project() {
    let created = parse_command_from([
        "norma",
        "brain",
        "wish",
        "create",
        "--owner",
        "me",
        "--title",
        "周五续费域名",
        "--project",
        "multi",
    ])
    .expect("wish create");
    assert_eq!(
        created.brain_op(),
        Some(&BrainOp::Wish {
            op: StaffWishOp::Create {
                owner: WishOwner::Me,
                title: "周五续费域名".into(),
                area_id: None,
                note: None,
            },
        }),
        "wish create --project multi 应解析为 area_id = None"
    );

    let updated = parse_command_from([
        "norma",
        "brain",
        "wish",
        "update",
        "w-1",
        "--project",
        "multi",
    ])
    .expect("wish update");
    assert_eq!(
        updated.brain_op(),
        Some(&BrainOp::Wish {
            op: StaffWishOp::Update {
                wish_id: "w-1".into(),
                title: None,
                note: None,
                area_id: Some(None),
            },
        }),
        "wish update --project multi 应显式表达改为多项目 Some(None)"
    );
}

/// 场景：幕僚通过 `--json` 调用知识地图的 create/patch/expand-fog/set-node-status，并能用单位置参数派活绑定地图节点。
/// 数据构造：合法的建图 JSON、修图 JSON、展开迷雾 JSON、状态更新命令以及带 `--map --node --project --replaces` 的 `task assign`。
/// 执行过程：逐条解析并检验字段。
/// 预期结果：全部映射到对应 `StaffMapOp` 与 `StaffOp::Assign`；只传 `--map` 缺 `--node` 被拒绝。
#[test]
fn map_cli_commands_and_assign_binding_parse() {
    let create_json = r#"{"destination_summary":"上线计费","nodes":[{"id":"dest","title":"上线","category":"destination","actor":"hitl"}]}"#;
    let create = parse_command_from([
        "norma",
        "brain",
        "map",
        "create",
        "--wish",
        "w-1",
        "--json",
        create_json,
    ])
    .expect("map create");
    assert!(
        matches!(
            create.brain_op(),
            Some(BrainOp::Map { op: StaffMapOp::Create { wish_id, payload } })
                if wish_id == "w-1"
                    && payload.nodes.len() == 1
                    && payload.nodes[0].category == MapNodeCategory::Destination
                    && payload.nodes[0].actor == NodeActor::Hitl
        ),
        "map create 应正确反序列化节点与终点摘要"
    );

    let patch = parse_command_from([
        "norma",
        "brain",
        "map",
        "patch",
        "m-1",
        "--rev",
        "3",
        "--json",
        r#"[{"op":"set_notes","notes":"保持零依赖"}]"#,
    ])
    .expect("map patch");
    assert!(
        matches!(
            patch.brain_op(),
            Some(BrainOp::Map {
                op: StaffMapOp::Patch {
                    map_id,
                    expected_revision: 3,
                    ops,
                }
            }) if map_id == "m-1"
                && matches!(ops.as_slice(), [MapPatchOp::SetNotes { notes }] if notes == "保持零依赖")
        ),
        "map patch 应携带乐观锁版本与操作列表"
    );

    let status = parse_command_from([
        "norma",
        "brain",
        "map",
        "set-node-status",
        "m-1",
        "--rev",
        "4",
        "--node",
        "n-1",
        "--status",
        "done",
        "--summary",
        "已定位耦合点",
        "--artifacts-json",
        r#"["crates/brain/src/staff.rs"]"#,
    ])
    .expect("set node status");
    assert!(
        matches!(
            status.brain_op(),
            Some(BrainOp::Map {
                op: StaffMapOp::SetNodeStatus {
                    map_id,
                    expected_revision: 4,
                    node_id,
                    status: NodeStatus::Done,
                    summary: Some(summary),
                    artifact_refs,
                    ..
                }
            }) if map_id == "m-1"
                && node_id == "n-1"
                && summary == "已定位耦合点"
                && artifact_refs == &["crates/brain/src/staff.rs"]
        ),
        "set-node-status 应携带结论摘要与关联产物路径"
    );

    let assign = parse_command_from([
        "norma",
        "brain",
        "task",
        "assign",
        "Alan",
        "--project",
        "area-1",
        "--map",
        "m-1",
        "--node",
        "n-2",
        "--replaces",
        "7",
        "--owner-of-proposal",
        "5",
        "--title",
        "实现接口",
        "--prompt",
        "写完并测试",
        "--why",
        "推进节点",
    ])
    .expect("single-session assign");
    assert!(
        matches!(
            assign.brain_op(),
            Some(BrainOp::Task {
                op: StaffOp::Assign {
                    task_id,
                    agent,
                    area_id: Some(area_id),
                    map_ref: Some(MapNodeRef { map_id, node_id }),
                    replaces: Some(7),
                    owner_of_proposal: Some(5),
                    ..
                }
            }) if task_id.is_empty()
                && agent == "Alan"
                && area_id == "area-1"
                && map_id == "m-1"
                && node_id == "n-2"
        ),
        "单会话 task assign 应允许省略 task_id 并携带全部跨项目和地图绑定字段"
    );

    let half_map = parse_command_from([
        "norma", "brain", "task", "assign", "Alan", "--map", "m-1", "--title", "T", "--prompt",
        "P", "--why", "W",
    ]);
    assert!(half_map.is_err(), "只传 --map 不传 --node 必须报错");
}

/// 场景：`--json-file` 载荷文件安全守卫拒绝目录穿越和非 `.tmp-*.json` 文件名。
/// 数据构造：传入 `../Cargo.toml` 和 `Cargo.toml`。
/// 执行过程：调用 `parse_command_from`。
/// 预期结果：两条均被拒绝，不泄露或删除外部文件。
#[test]
fn map_json_file_rejects_escape_and_non_tmp_names() {
    let escape = parse_command_from([
        "norma",
        "brain",
        "map",
        "create",
        "--wish",
        "w-1",
        "--json-file",
        "../Cargo.toml",
    ]);
    assert!(escape.is_err(), "越出当前沙盒目录的 --json-file 必须被拦截");

    let non_tmp = parse_command_from([
        "norma",
        "brain",
        "map",
        "create",
        "--wish",
        "w-1",
        "--json-file",
        "Cargo.toml",
    ]);
    assert!(
        non_tmp.is_err(),
        "非 .tmp-*.json 命名的 --json-file 必须被拦截"
    );
}
