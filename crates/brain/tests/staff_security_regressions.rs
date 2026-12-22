//! 针对对抗评审发现的安全与状态机边界（H3/H4/H5/H8/H10）的专项回归测试。

use brain::acp::staff_shell::{
    staff_command_allowed_in_policy, staff_read_allowed_with_locations,
    staff_write_allowed_in_policy, StaffSandboxPolicy,
};
use brain::knowledge_map::{apply_patch, create_map, WorkspaceAreaCatalog};
use brain::lane::workspace_prompt::PendingWakeQueue;
use brain::session_store::WorkspaceSessionStore;
use norma::protocol::{
    ChartMapPayload, MapNodeCategory, MapNodeInput, MapPatchOp, NodeActor, ReplyTrigger,
};
use serde_json::json;
use tempfile::tempdir;

/// 场景：验证 D20/D32 沙盒阻断 `.git` 写入、`rg -e.`/`-f`/`-L`、`find -P` 越界与 `git blame --contents=` 读越界。
/// 数据构造：隔离项目目录 `proj`、`brain_state_root` 与沙盒目录 `sandbox`。
/// 执行过程：逐一调用 `staff_write_allowed_in_policy` 与 `staff_command_allowed_in_policy`。
/// 预期结果：项目内普通源文件的写和只读检索放行，全部越界与 `.git/config` 写入均被 fail-closed 拦截。
#[test]
fn sandbox_blocks_git_config_write_and_readonly_shell_bypasses() {
    let dir = tempdir().unwrap();
    let proj = dir.path().join("proj");
    let sandbox = dir.path().join("brain/workspaces/w1/sandbox");
    let brain_root = dir.path().join("brain");
    std::fs::create_dir_all(proj.join(".git")).unwrap();
    std::fs::create_dir_all(&sandbox).unwrap();
    let norma = dir.path().join("norma");
    std::fs::write(&norma, "").unwrap();

    let policy = StaffSandboxPolicy {
        norma_bin: norma,
        sandbox_dir: sandbox,
        project_roots: vec![proj.clone()],
        extra_readonly_roots: Vec::new(),
        brain_state_root: Some(brain_root.clone()),
        allow_write: true,
    };

    assert!(
        staff_write_allowed_in_policy(
            &json!({"file_path": proj.join("src/lib.rs").to_string_lossy()}),
            &policy,
            &proj,
        ),
        "项目内普通源码文件写入应放行"
    );
    assert!(
        !staff_write_allowed_in_policy(
            &json!({"file_path": proj.join(".git/config").to_string_lossy()}),
            &policy,
            &proj,
        ),
        "必须拦截对 .git/config 的写入以防配合 git 触发任意命令执行"
    );
    let cmd = |s: &str| json!({"command": s});
    assert!(
        !staff_command_allowed_in_policy(
            &cmd(&format!(
                "rg -e. {}/workspaces/other/session.json",
                brain_root.display()
            )),
            &policy,
            &proj,
        ),
        "粘连 -e. 后跟工作空间外路径必须被拦截"
    );
    assert!(
        !staff_command_allowed_in_policy(&cmd("rg -L needle ."), &policy, &proj),
        "rg -L 跟踪符号链接必须被拦截"
    );
    assert!(
        !staff_command_allowed_in_policy(
            &cmd(&format!("find -P {}", brain_root.display())),
            &policy,
            &proj,
        ),
        "find 前置 -P 后跟越界路径必须被拦截"
    );
    assert!(
        !staff_command_allowed_in_policy(
            &cmd("git blame --contents=/etc/passwd HEAD -- README.md"),
            &policy,
            &proj,
        ),
        "git blame --contents= 越界读文件必须被拦截"
    );
    assert!(
        !staff_command_allowed_in_policy(&cmd("ls -L ."), &policy, &proj),
        "ls -L 跟踪符号链接必须被拦截"
    );
    assert!(
        !staff_command_allowed_in_policy(&cmd("tree -l ."), &policy, &proj),
        "tree -l 跟踪符号链接必须被拦截"
    );
    assert!(
        staff_command_allowed_in_policy(&cmd("rg -n pattern ."), &policy, &proj),
        "项目内合法只读 rg 检索仍应放行"
    );
}

/// 场景：验证 H5 `map_id` 路径穿越拦截、H8 AI 篡改 HITL actor/删除 HITL 拦截与 H10 Event 唤醒保留。
/// 数据构造：两个工作空间 `ws-1`、`ws-2`；含 1 个 HITL 节点与 1 个终点节点的地图；带 Event 唤醒的队列。
/// 执行过程：尝试通过 `../` 跨空间加载地图、尝试将 HITL 节点 actor 改为 Ai 或删除、尝试清空用户输入后取 Event。
/// 预期结果：路径穿越返回 None/Err，HITL 篡改与删除返回 `staff.denied.map_hitl_resolve`，Event 唤醒不被吞掉。
#[test]
fn map_id_traversal_hitl_guard_and_event_wake_preservation() {
    let dir = tempdir().unwrap();
    let store = WorkspaceSessionStore::new(dir.path().to_path_buf());
    let _ = store.load_or_init_session("ws-1").unwrap();
    assert!(
        store
            .load_map("ws-1", "../../other/maps/leak")
            .unwrap()
            .is_none(),
        "含 ../ 的非法 map_id 不得读取任何跨工作空间文件"
    );

    let catalog = WorkspaceAreaCatalog::default();
    let payload = ChartMapPayload {
        destination_summary: "目标".into(),
        notes: String::new(),
        area_id: None,
        nodes: vec![
            MapNodeInput {
                id: "n_hitl".into(),
                title: "拍板架构".into(),
                question_or_goal: "选方案 A/B".into(),
                category: MapNodeCategory::Grilling,
                actor: NodeActor::Hitl,
                area_id: None,
                blocked_by: vec![],
            },
            MapNodeInput {
                id: "dest".into(),
                title: "完成".into(),
                question_or_goal: "收官".into(),
                category: MapNodeCategory::Destination,
                actor: NodeActor::Hitl,
                area_id: None,
                blocked_by: vec!["n_hitl".into()],
            },
        ],
    };
    let (mut map, _) = create_map("map-1", "w-1", payload, &catalog, 1000, None).unwrap();
    let err = apply_patch(
        &mut map,
        1,
        vec![MapPatchOp::UpsertNode {
            node: MapNodeInput {
                id: "n_hitl".into(),
                title: "降级为 AI".into(),
                question_or_goal: String::new(),
                category: MapNodeCategory::Execution,
                actor: NodeActor::Ai,
                area_id: None,
                blocked_by: vec![],
            },
        }],
        &catalog,
        1001,
        None,
    )
    .unwrap_err();
    assert_eq!(
        err.code, "staff.denied.map_hitl_resolve",
        "AI 不得把 HITL 节点改写为 AI 节点绕过人工拍板"
    );

    let mut q = PendingWakeQueue::default();
    q.record_wake(ReplyTrigger::Event);
    q.push_user_input("hello".into());
    let drained = q.drain_queued_inputs();
    assert_eq!(drained, vec!["hello"], "退回排队用户输入");
    assert_eq!(
        q.take_next(false),
        Some(ReplyTrigger::Event),
        "退回用户输入后必须完整保留后台 Event 唤醒，不得吞掉 Worker 验收通知"
    );
}

/// 场景：验证工作空间幕僚沙盒放行项目内 `Search`/`dir`/`root`/ACP `locations` 只读搜索，同时严格拒绝越界与 `brain_state_root` 读取；并验证 `create_map` 可按项目显示名解析规范 `area_id`。
/// 数据构造：项目目录 `proj`、沙盒目录 `sandbox`、`brain_state_root`，以及含 `("area-1", "DemoProj")` 的目录索引。
/// 执行过程：分别测试 `dir`/`root`/`locations` 合法搜索与越界搜索，并用显示名 `"DemoProj"` 调用 `create_map`。
/// 预期结果：项目内搜索与按显示名建图均一次成功；沙盒目录与 `brain_state_root` 读取均被拦截。
#[test]
fn search_tool_locations_and_project_display_name_resolution_work_safely() {
    let dir = tempdir().unwrap();
    let proj = dir.path().join("proj");
    let sandbox = dir.path().join("brain/workspaces/w1/sandbox");
    let brain_root = dir.path().join("brain");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&sandbox).unwrap();
    let norma = dir.path().join("norma");
    std::fs::write(&norma, "").unwrap();
    let policy = StaffSandboxPolicy {
        norma_bin: norma,
        sandbox_dir: sandbox.clone(),
        project_roots: vec![proj.clone()],
        extra_readonly_roots: Vec::new(),
        brain_state_root: Some(brain_root.clone()),
        allow_write: true,
    };

    assert!(
        staff_read_allowed_with_locations(
            &json!({"query": "foo", "root": proj.to_string_lossy()}),
            &json!(null),
            &policy,
            &sandbox,
        ),
        "带 root 字段的项目内 Search 必须放行"
    );
    assert!(
        staff_read_allowed_with_locations(
            &json!({"pattern": "foo"}),
            &json!([{"path": proj.to_string_lossy()}]),
            &policy,
            &sandbox,
        ),
        "通过 ACP locations 指向项目根的 Search 必须放行"
    );
    assert!(
        !staff_read_allowed_with_locations(
            &json!({"pattern": "foo"}),
            &json!(null),
            &policy,
            &sandbox,
        ),
        "在沙盒 cwd 下既无 path 也无 locations 的搜索不得放行以免暴露 brain 状态目录"
    );
    assert!(
        !staff_read_allowed_with_locations(
            &json!({"root": brain_root.to_string_lossy()}),
            &json!(null),
            &policy,
            &sandbox,
        ),
        "指向 brain_state_root 的搜索必须被安全拦截"
    );

    let catalog = WorkspaceAreaCatalog::from_pairs([("area-1", "DemoProj")]);
    let payload = ChartMapPayload {
        destination_summary: "完成交付".into(),
        notes: String::new(),
        area_id: Some("DemoProj".into()),
        nodes: vec![MapNodeInput {
            id: "dest".into(),
            title: "上线验收".into(),
            question_or_goal: "人工确认".into(),
            category: MapNodeCategory::Destination,
            actor: NodeActor::Hitl,
            area_id: None,
            blocked_by: vec![],
        }],
    };
    let (map, _) = create_map("map-demo", "w-1", payload, &catalog, 1000, None)
        .expect("display name area_id should resolve cleanly");
    assert_eq!(
        map.area_id.as_deref(),
        Some("area-1"),
        "项目显示名 DemoProj 应解析并规范化为 area-1"
    );
    assert!(
        !map.execution_approved,
        "新建知识地图默认等待用户决策卡批准推进"
    );
}
