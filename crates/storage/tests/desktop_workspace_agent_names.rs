use canvas::AgentProfile;
use storage::{
    AgentDefinitionStore, AgentDefinitionUpdate, DatabasePaths, DesktopProjectArea,
    DesktopWorkspaceStore, NewAgentDefinition, ProjectStore, StorageError,
};

fn input(name: &str) -> NewAgentDefinition {
    NewAgentDefinition {
        name: name.into(),
        runtime_profile: AgentProfile::Codex,
        workflow_description: String::new(),
    }
}

fn definitions(paths: &DatabasePaths, area: &DesktopProjectArea) -> AgentDefinitionStore {
    ProjectStore::initialize_for_desktop_definitions(paths, &area.project_key)
        .expect("应初始化项目级定义库")
        .agent_definition_store()
        .with_workspace_peers(paths.app_db_path(), &area.project_key)
}

/// 场景：同一工作空间里的两个项目各有独立定义库，Agent 名称仍须在工作空间内唯一。
///
/// 数据构造：工作空间甲含项目 A、B；工作空间乙只含项目 C；A 已有 Alan、Bella（Bella 语音别名 贝拉）。
/// 执行过程：在 B 创建 Alan、贝拉、改名为 Alan，查询 B 的占用名；在 C 创建 Alan。
/// 预期结果：B 的三次写入都报名称冲突且占用名含 A 的名字；C 不受甲空间约束可创建 Alan。
#[test]
fn agent_names_are_unique_across_projects_in_one_workspace() {
    let temp = tempfile::tempdir().expect("应创建隔离目录");
    let paths = DatabasePaths::isolated_test(&temp.path().join("data"));
    let catalog = DesktopWorkspaceStore::new(paths.app_db_path().to_owned());
    let [root_a, root_b, root_c] = ["a", "b", "c"].map(|name| {
        let root = temp.path().join(name);
        std::fs::create_dir(&root).expect("项目目录应存在");
        root
    });
    let alpha = catalog.create("Alpha").expect("应创建甲空间");
    let beta = catalog.create("Beta").expect("应创建乙空间");
    let area_a = catalog.add_project(&alpha.id, &root_a).expect("甲应添加 A");
    let area_b = catalog.add_project(&alpha.id, &root_b).expect("甲应添加 B");
    let area_c = catalog.add_project(&beta.id, &root_c).expect("乙应添加 C");
    let store_a = definitions(&paths, &area_a);
    let store_b = definitions(&paths, &area_b);
    store_a.create(&input("Alan")).expect("A 应创建 Alan");
    store_a.create(&input("Bella")).expect("A 应创建 Bella");

    for name in ["Alan", "alan", "贝拉"] {
        assert!(
            matches!(
                store_b.create(&input(name)),
                Err(StorageError::AgentNameConflict { .. })
            ),
            "B 创建 {name} 应与同空间 A 的定义冲突"
        );
    }
    let chloe = store_b.create(&input("Chloe")).expect("B 应可创建未占用名");
    let rename = store_b.update(&AgentDefinitionUpdate {
        id: chloe.id,
        name: "Alan".into(),
        runtime_profile: AgentProfile::Codex,
        workflow_description: String::new(),
        enabled: true,
        sort_order: 0,
    });
    assert!(
        matches!(rename, Err(StorageError::AgentNameConflict { .. })),
        "B 改名为 Alan 应与同空间 A 的定义冲突"
    );
    let occupied = store_b.occupied_names().expect("应列出空间占用名");
    for name in ["Alan", "Bella", "Chloe"] {
        assert!(
            occupied.iter().any(|occupied| occupied == name),
            "B 的占用名应含 {name}，实际 {occupied:?}"
        );
    }

    definitions(&paths, &area_c)
        .create(&input("Alan"))
        .expect("其他工作空间的项目不受甲空间名称约束");
}

/// 场景：修复前已在同一工作空间两个项目里各建了同名 Agent，加载时迁移须只改掉一方。
///
/// 数据构造：甲空间含 A、B；绕过空间查重（未绑定 peers）在 A、B 各建 Alan，B 另建 Bella。
/// 执行过程：先对 B、再对 A 执行去重迁移，然后再各跑一遍。
/// 预期结果：两次首跑合计只改名 1 个且新名不是 Alan；两库名称无交集；Bella 不变；重跑不再改名。
#[test]
fn rename_workspace_duplicates_renames_exactly_one_side() {
    let temp = tempfile::tempdir().expect("应创建隔离目录");
    let paths = DatabasePaths::isolated_test(&temp.path().join("data"));
    let catalog = DesktopWorkspaceStore::new(paths.app_db_path().to_owned());
    let [root_a, root_b] = ["a", "b"].map(|name| {
        let root = temp.path().join(name);
        std::fs::create_dir(&root).expect("项目目录应存在");
        root
    });
    let alpha = catalog.create("Alpha").expect("应创建甲空间");
    let area_a = catalog.add_project(&alpha.id, &root_a).expect("甲应添加 A");
    let area_b = catalog.add_project(&alpha.id, &root_b).expect("甲应添加 B");
    let unchecked = |area: &DesktopProjectArea| {
        ProjectStore::initialize_for_desktop_definitions(&paths, &area.project_key)
            .expect("应初始化项目级定义库")
            .agent_definition_store()
    };
    unchecked(&area_a)
        .create(&input("Alan"))
        .expect("A 应建 Alan");
    unchecked(&area_b)
        .create(&input("Alan"))
        .expect("模拟旧数据：B 也建 Alan");
    unchecked(&area_b)
        .create(&input("Bella"))
        .expect("B 应建 Bella");
    let store_a = definitions(&paths, &area_a);
    let store_b = definitions(&paths, &area_b);

    let renamed = [&store_b, &store_a]
        .map(|store| store.rename_workspace_duplicates().expect("迁移应成功"))
        .concat();

    assert_eq!(renamed.len(), 1, "只应改名重名的一方，实际 {renamed:?}");
    assert_ne!(renamed[0].name, "Alan", "改名后不应仍是 Alan");
    let names = |store: &AgentDefinitionStore| {
        store
            .list()
            .expect("应列出定义")
            .into_iter()
            .map(|definition| definition.name)
            .collect::<Vec<_>>()
    };
    let (names_a, names_b) = (names(&store_a), names(&store_b));
    assert!(
        names_a.iter().all(|name| !names_b.contains(name)),
        "A {names_a:?} 与 B {names_b:?} 不应再有同名"
    );
    assert!(
        names_b.contains(&"Bella".to_string()),
        "未重名的 Bella 应保持不变"
    );
    for store in [&store_a, &store_b] {
        assert!(
            store
                .rename_workspace_duplicates()
                .expect("重跑应成功")
                .is_empty(),
            "重跑迁移不应再改名"
        );
    }
}
