use canvas::{
    AgentProfile, AgentSpec, CanvasNodeKind, CanvasNodeSnapshot, CanvasRect, DocumentSnapshot,
    Vec2, Viewport,
};
use std::collections::HashSet;
use storage::{
    AgentDefinitionStore, DatabasePaths, DesktopProjectArea, DesktopWorkspaceStore,
    NewAgentDefinition, ProjectStore,
};

fn input(name: &str) -> NewAgentDefinition {
    NewAgentDefinition {
        name: name.into(),
        runtime_profile: AgentProfile::Codex,
        workflow_description: String::new(),
    }
}

fn setup_areas(
    temp: &tempfile::TempDir,
    names: &[&str],
) -> (DatabasePaths, Vec<DesktopProjectArea>) {
    let paths = DatabasePaths::isolated_test(&temp.path().join("data"));
    let catalog = DesktopWorkspaceStore::new(paths.app_db_path().to_owned());
    let ws = catalog.create("Alpha").expect("应创建工作空间");
    let areas = names
        .iter()
        .map(|name| {
            let root = temp.path().join(name);
            std::fs::create_dir(&root).expect("项目目录应存在");
            catalog.add_project(&ws.id, &root).expect("应添加项目")
        })
        .collect();
    (paths, areas)
}

fn definitions(paths: &DatabasePaths, area: &DesktopProjectArea) -> AgentDefinitionStore {
    ProjectStore::initialize_for_desktop_definitions(paths, &area.project_key)
        .expect("应初始化项目级定义库")
        .agent_definition_store()
        .with_workspace_peers(paths.app_db_path(), &area.project_key)
}

fn unchecked(paths: &DatabasePaths, area: &DesktopProjectArea) -> AgentDefinitionStore {
    ProjectStore::initialize_for_desktop_definitions(paths, &area.project_key)
        .expect("应初始化项目级定义库")
        .agent_definition_store()
}

fn set_created_at(paths: &DatabasePaths, area: &DesktopProjectArea, id: i64, created_at: i64) {
    let store = ProjectStore::initialize_for_desktop_definitions(paths, &area.project_key)
        .expect("应打开定义库");
    rusqlite::Connection::open(store.path())
        .expect("应连接测试定义库")
        .execute(
            "UPDATE agent_definitions SET created_at_unix = ?1 WHERE id = ?2",
            rusqlite::params![created_at, id],
        )
        .expect("应更新创建时间");
}

fn canvas_path(paths: &DatabasePaths, area: &DesktopProjectArea) -> std::path::PathBuf {
    ProjectStore::initialize_for_desktop_area(
        paths,
        &area.root,
        &area.desktop_workspace_id,
        &area.id,
    )
    .expect("应初始化测试画布")
    .path()
    .to_path_buf()
}

fn set_active_card(paths: &DatabasePaths, area: &DesktopProjectArea, def_id: i64, alias: &str) {
    let project = ProjectStore::initialize_for_desktop_area(
        paths,
        &area.root,
        &area.desktop_workspace_id,
        &area.id,
    )
    .expect("应初始化测试画布");
    project
        .canvas_store()
        .save_snapshot(&DocumentSnapshot {
            nodes: vec![CanvasNodeSnapshot {
                id: 1,
                kind: CanvasNodeKind::Agent(AgentSpec {
                    profile: AgentProfile::Codex,
                    alias: Some(alias.to_string()),
                    definition_id: Some(def_id),
                    mobile_control: false,
                }),
                bounds: CanvasRect {
                    origin: Vec2 { x: 0.0, y: 0.0 },
                    size: Vec2 { x: 100.0, y: 100.0 },
                },
                z_index: 0,
            }],
            viewport: Viewport::default(),
            layout: Default::default(),
        })
        .expect("应保存画布快照");
}

/// 场景：单个兄弟项目画布损坏时，不应中止对其余健康兄弟的去重，且仍须避开损坏兄弟已占用的名称。
///
/// 数据构造：
///   同空间 3 个项目 A（健康，Alan created=100）、B（画布写入非法字节，Bella created=100）、
///   C（健康，Alan 与 Bella 均 created=200）。
///
/// 执行过程：对 C 执行 rename_workspace_duplicates。
/// 预期结果：
///   - 正断言：C 的 Alan 被改为既非 Alan 也非 Bella 的新名（Bruno）；C 的 Bella 保留（暂缓裁决）。
///   - 负断言：调用不得因 B 画布损坏而返回 Err；C 不得撞名 Bella。
#[test]
fn broken_sibling_canvas_defers_only_that_peer_and_keeps_its_names_occupied() {
    let temp = tempfile::tempdir().expect("应创建隔离目录");
    let (paths, areas) = setup_areas(&temp, &["a", "b", "c"]);
    let (area_a, area_b, area_c) = (&areas[0], &areas[1], &areas[2]);
    let a_alan = unchecked(&paths, area_a)
        .create(&input("Alan"))
        .expect("A 建 Alan");
    let b_bella = unchecked(&paths, area_b)
        .create(&input("Bella"))
        .expect("B 建 Bella");
    let c_alan = unchecked(&paths, area_c)
        .create(&input("Alan"))
        .expect("C 建 Alan");
    let c_bella = unchecked(&paths, area_c)
        .create(&input("Bella"))
        .expect("C 建 Bella");
    set_created_at(&paths, area_a, a_alan.id, 100);
    set_created_at(&paths, area_b, b_bella.id, 100);
    set_created_at(&paths, area_c, c_alan.id, 200);
    set_created_at(&paths, area_c, c_bella.id, 200);
    std::fs::write(canvas_path(&paths, area_b), b"not-a-sqlite-db").expect("应写入损坏画布");

    let store_c = definitions(&paths, area_c);
    let renamed = store_c
        .rename_workspace_duplicates()
        .expect("损坏兄弟画布不应中止 C 的其余去重");
    assert_eq!(renamed.len(), 1, "应只重命名与健康兄弟 A 冲突的 Alan");
    assert_eq!(renamed[0].id, c_alan.id, "被重命名的应是 C 的 Alan");
    assert_eq!(
        renamed[0].name, "Bruno",
        "新名必须跳过损坏兄弟 B 占用的 Bella，分得 Bruno"
    );
    let c_names: HashSet<_> = store_c
        .list()
        .expect("读 C")
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert!(
        c_names.contains("Bella"),
        "与损坏兄弟 B 的 Bella 裁决应延后，不误改 C 的 Bella"
    );
}

/// 场景：自身画布损坏时必须 fail-closed 返回 Err，绝不把自身活跃卡片误判为闲置而改名。
///
/// 数据构造：A 持更早（100）闲置 Grace；B 持更晚（200）活跃 Grace，随后 B 的画布被损坏。
/// 执行过程：对 B 调用 rename_workspace_duplicates。
/// 预期结果：
///   - 正断言：返回 Err；B 的定义仍叫 Grace。
///   - 负断言：B 的 Grace 不得被改名。
#[test]
fn broken_self_canvas_fails_closed_without_renaming_self() {
    let temp = tempfile::tempdir().expect("应创建隔离目录");
    let (paths, areas) = setup_areas(&temp, &["a", "b"]);
    let (area_a, area_b) = (&areas[0], &areas[1]);
    let a = unchecked(&paths, area_a)
        .create(&input("Grace"))
        .expect("A 建 Grace");
    let b = unchecked(&paths, area_b)
        .create_quick(&input("Grace"))
        .expect("B 建 Grace");
    set_created_at(&paths, area_a, a.id, 100);
    set_created_at(&paths, area_b, b.id, 200);
    set_active_card(&paths, area_b, b.id, "Grace");
    std::fs::write(canvas_path(&paths, area_b), b"corrupt-canvas").expect("应损坏 B 画布");

    let store_b = definitions(&paths, area_b);
    assert!(
        store_b.rename_workspace_duplicates().is_err(),
        "自身画布不可读时必须 fail-closed 返回 Err"
    );
    assert_eq!(
        store_b.list().expect("读 B")[0].name,
        "Grace",
        "fail-closed 后 B 的 Grace 不得被改名"
    );
}

/// 场景：工作空间含非法旧名称（如 `Code Reviewer`）时，应忽略它并继续修复其余合法重名。
///
/// 数据构造：A 含 Alan（created=100）与直接写入 SQLite 的非法名 `Code Reviewer`；B 含 Alan（200）。
/// 执行过程：对 B 执行 rename_workspace_duplicates。
/// 预期结果：
///   - 正断言：B 的 Alan 成功改名为 Bella。
///   - 负断言：B 不得因非法旧名提前中断而仍留为 Alan。
#[test]
fn invalid_legacy_name_does_not_abort_deduplication() {
    let temp = tempfile::tempdir().expect("应创建隔离目录");
    let (paths, areas) = setup_areas(&temp, &["a", "b"]);
    let (area_a, area_b) = (&areas[0], &areas[1]);
    let a_alan = unchecked(&paths, area_a)
        .create(&input("Alan"))
        .expect("A 建 Alan");
    let b_alan = unchecked(&paths, area_b)
        .create(&input("Alan"))
        .expect("B 建 Alan");
    set_created_at(&paths, area_a, a_alan.id, 100);
    set_created_at(&paths, area_b, b_alan.id, 200);
    let a_db = ProjectStore::initialize_for_desktop_definitions(&paths, &area_a.project_key)
        .expect("打开 A 库");
    rusqlite::Connection::open(a_db.path())
        .expect("连接 A 库")
        .execute(
            "INSERT INTO agent_definitions \
             (name, name_key, speech_alias, runtime_profile, workflow_description, enabled, sort_order, origin, created_at_unix, updated_at_unix) \
             VALUES ('Code Reviewer', 'code reviewer', NULL, 'codex', '', 1, 0, 'explicit', 50, 50)",
            [],
        )
        .expect("应插入非法旧名");

    let store_b = definitions(&paths, area_b);
    let renamed = store_b
        .rename_workspace_duplicates()
        .expect("非法旧名不应导致去重失败");
    assert_eq!(renamed.len(), 1, "B 的 Alan 仍应被正常改名");
    assert_ne!(renamed[0].name, "Alan", "B 不得因提前 break 而保留重名");
    assert_eq!(renamed[0].name, "Bella", "B 应分得下一个可用内置名 Bella");
}

/// 场景：验证语音别名（Alan vs 艾伦）、大小写（grace vs Grace）、空白描述与 explicit 优先顺序。
///
/// 数据构造：
///   A（均 created=100，均闲置）：Alan（纯空白描述）、grace（quick_card）。
///   B（均 created=200，均闲置）：艾伦（有非空描述）、Grace（explicit）。
///
/// 执行过程：对 B、A 依次执行 rename_workspace_duplicates。
/// 预期结果：
///   - 正断言：B 保留 艾伦 与 Grace（有描述胜纯空白，explicit 胜 quick_card）。
///   - 负断言：A 不再持有 Alan 或 grace。
#[test]
fn speech_alias_case_whitespace_and_explicit_rank_correctly() {
    let temp = tempfile::tempdir().expect("应创建隔离目录");
    let (paths, areas) = setup_areas(&temp, &["a", "b"]);
    let (area_a, area_b) = (&areas[0], &areas[1]);
    let raw_a = unchecked(&paths, area_a);
    let a_alan = raw_a
        .create(&NewAgentDefinition {
            name: "Alan".into(),
            runtime_profile: AgentProfile::Codex,
            workflow_description: "   \n\t  ".into(),
        })
        .expect("A 建空白描述 Alan");
    let a_grace = raw_a
        .create_quick(&input("grace"))
        .expect("A 建 quick grace");
    set_created_at(&paths, area_a, a_alan.id, 100);
    set_created_at(&paths, area_a, a_grace.id, 100);

    let raw_b = unchecked(&paths, area_b);
    let b_alan = raw_b
        .create(&NewAgentDefinition {
            name: "艾伦".into(),
            runtime_profile: AgentProfile::Codex,
            workflow_description: "代码审查".into(),
        })
        .expect("B 建有描述 艾伦");
    let b_grace = raw_b.create(&input("Grace")).expect("B 建 explicit Grace");
    set_created_at(&paths, area_b, b_alan.id, 200);
    set_created_at(&paths, area_b, b_grace.id, 200);

    let (store_a, store_b) = (definitions(&paths, area_a), definitions(&paths, area_b));
    store_b.rename_workspace_duplicates().expect("B 去重应成功");
    store_a.rename_workspace_duplicates().expect("A 去重应成功");
    let a_names: HashSet<_> = store_a
        .list()
        .expect("读 A")
        .into_iter()
        .map(|d| d.name)
        .collect();
    let b_names: HashSet<_> = store_b
        .list()
        .expect("读 B")
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert!(
        b_names.contains("艾伦") && b_names.contains("Grace"),
        "B 的有描述 艾伦 与 explicit Grace 应保留，实际 {b_names:?}"
    );
    assert!(
        !a_names.contains("Alan") && !a_names.contains("grace"),
        "A 的空白描述 Alan 与 quick grace 必须改名，实际 {a_names:?}"
    );
}
