use canvas::{
    AgentProfile, AgentSpec, CanvasNodeKind, CanvasNodeSnapshot, CanvasRect, DocumentSnapshot,
    Vec2, Viewport,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Barrier};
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

fn unchecked_definitions(paths: &DatabasePaths, area: &DesktopProjectArea) -> AgentDefinitionStore {
    ProjectStore::initialize_for_desktop_definitions(paths, &area.project_key)
        .expect("应初始化项目级定义库")
        .agent_definition_store()
}

fn set_created_at(paths: &DatabasePaths, area: &DesktopProjectArea, id: i64, created_at: i64) {
    let store = ProjectStore::initialize_for_desktop_definitions(paths, &area.project_key)
        .expect("应打开项目级定义库");
    rusqlite::Connection::open(store.path())
        .expect("应连接测试定义库")
        .execute(
            "UPDATE agent_definitions SET created_at_unix = ?1 WHERE id = ?2",
            rusqlite::params![created_at, id],
        )
        .expect("应更新测试创建时间");
}

fn set_active_cards(
    paths: &DatabasePaths,
    area: &DesktopProjectArea,
    entries: &[(u64, i64, &str)],
) {
    let project = ProjectStore::initialize_for_desktop_area(
        paths,
        &area.root,
        &area.desktop_workspace_id,
        &area.id,
    )
    .expect("应初始化测试桌面画布");
    let nodes = entries
        .iter()
        .map(|(node_id, def_id, alias)| CanvasNodeSnapshot {
            id: *node_id,
            kind: CanvasNodeKind::Agent(AgentSpec {
                profile: AgentProfile::Codex,
                alias: Some((*alias).to_string()),
                definition_id: Some(*def_id),
                mobile_control: false,
            }),
            bounds: CanvasRect {
                origin: Vec2 { x: 0.0, y: 0.0 },
                size: Vec2 { x: 100.0, y: 100.0 },
            },
            z_index: 0,
        })
        .collect();
    project
        .canvas_store()
        .save_snapshot(&DocumentSnapshot {
            nodes,
            viewport: Viewport::default(),
            layout: Default::default(),
        })
        .expect("应保存测试画布快照");
}

/// 场景：工作空间去重必须优先保留画布上正在活跃的卡片，不能被更早创建的闲置空壳挤掉。
///
/// 数据构造（含关键数值推导）：
///   A 持更早（created=100）且无画布卡片的 explicit Grace；
///   B 持更晚（created=200）且在画布快照中活跃（node_id=1）的 quick_card Grace。
///   分别在两套隔离目录中按 [A, B] 与 [B, A] 两种顺序执行，验证结果与加载顺序无关。
///
/// 执行过程：
///   1. 绕过 peer 查重在 A、B 各建 Grace，写入创建时间与 B 的画布快照。
///   2. 绑定 workspace_peers 后按指定顺序各调用一次 rename_workspace_duplicates。
///   3. 重跑验证幂等性。
///
/// 预期结果：
///   - 正断言：两种顺序下 B 的活跃定义均保持 Grace；重跑均返回空。
///   - 负断言：A 的闲置定义不再保留 Grace。
#[test]
fn rename_workspace_duplicates_keeps_active_canvas_card_over_older_idle_definition() {
    for a_first in [true, false] {
        let temp = tempfile::tempdir().expect("应创建隔离目录");
        let (paths, areas) = setup_areas(&temp, &["a", "b"]);
        let (area_a, area_b) = (&areas[0], &areas[1]);
        let idle = unchecked_definitions(&paths, area_a)
            .create(&input("Grace"))
            .expect("A 应创建闲置 Grace");
        let active = unchecked_definitions(&paths, area_b)
            .create_quick(&input("Grace"))
            .expect("B 应创建活跃 Grace");
        set_created_at(&paths, area_a, idle.id, 100);
        set_created_at(&paths, area_b, active.id, 200);
        set_active_cards(&paths, area_b, &[(1, active.id, "Grace")]);

        let (store_a, store_b) = (definitions(&paths, area_a), definitions(&paths, area_b));
        let order = if a_first {
            [&store_a, &store_b]
        } else {
            [&store_b, &store_a]
        };
        for store in order {
            store.rename_workspace_duplicates().expect("去重应成功");
        }
        let a_name = store_a.list().expect("应读 A").remove(0).name;
        let b_name = store_b.list().expect("应读 B").remove(0).name;
        assert_eq!(b_name, "Grace", "a_first={a_first} 活跃卡片应保留 Grace");
        assert_ne!(a_name, "Grace", "a_first={a_first} 闲置空壳必须让位改名");
        assert!(
            store_a
                .rename_workspace_duplicates()
                .expect("A 重跑")
                .is_empty()
                && store_b
                    .rename_workspace_duplicates()
                    .expect("B 重跑")
                    .is_empty(),
            "重跑去重不应再次改名"
        );
    }
}

/// 场景：共享项目在另一工作空间画布上活跃时，也不应被当前工作空间的更早闲置定义挤掉。
///
/// 数据构造：
///   空间 Alpha 含 A、B；空间 Beta 也挂载共享项目 B。A 持更早（100）闲置 Grace；
///   B 持更晚（200）Grace，且仅在 Beta 的画布快照上有活跃卡片。
///
/// 执行过程：对 B、A 依次执行 rename_workspace_duplicates。
/// 预期结果：
///   - 正断言：B 保留 Grace。
///   - 负断言：A 的闲置定义不再叫 Grace。
#[test]
fn rename_workspace_duplicates_respects_active_card_in_other_workspace() {
    let temp = tempfile::tempdir().expect("应创建隔离目录");
    let paths = DatabasePaths::isolated_test(&temp.path().join("data"));
    let catalog = DesktopWorkspaceStore::new(paths.app_db_path().to_owned());
    let alpha = catalog.create("Alpha").expect("应创建 Alpha");
    let beta = catalog.create("Beta").expect("应创建 Beta");
    let [root_a, root_b] = ["a", "b"].map(|name| {
        let root = temp.path().join(name);
        std::fs::create_dir(&root).expect("项目目录应存在");
        root
    });
    let area_a = catalog.add_project(&alpha.id, &root_a).expect("Alpha 添 A");
    let area_b_alpha = catalog.add_project(&alpha.id, &root_b).expect("Alpha 添 B");
    let area_b_beta = catalog.add_project(&beta.id, &root_b).expect("Beta 添 B");

    let idle = unchecked_definitions(&paths, &area_a)
        .create(&input("Grace"))
        .expect("A 建闲置 Grace");
    let active = unchecked_definitions(&paths, &area_b_alpha)
        .create_quick(&input("Grace"))
        .expect("B 建 Grace");
    set_created_at(&paths, &area_a, idle.id, 100);
    set_created_at(&paths, &area_b_alpha, active.id, 200);
    set_active_cards(&paths, &area_b_beta, &[(1, active.id, "Grace")]);

    let store_a = definitions(&paths, &area_a);
    let store_b = definitions(&paths, &area_b_alpha);
    store_b.rename_workspace_duplicates().expect("B 去重");
    store_a.rename_workspace_duplicates().expect("A 去重");
    assert_eq!(
        store_b.list().expect("读 B")[0].name,
        "Grace",
        "跨空间活跃卡片应保留 Grace"
    );
    assert_ne!(
        store_a.list().expect("读 A")[0].name,
        "Grace",
        "Alpha 闲置空壳应让位改名"
    );
}

/// 场景：内置名池仅剩 1 个空位时，同项目内需改名的活跃卡片应优先于 id 更小的闲置定义拿走内置名。
///
/// 数据构造（含关键数值推导）：
///   `agent::builtin_agent_names()` 共 30 个；项目 A 占前 29 个（created=100），
///   仅剩最后 1 个 `last_builtin`（索引 29）。A 的 Bella 活跃，保证 B 的活跃 Bella 也须改名。
///   项目 B 建 id 更小的闲置 Alan（created=200）与 id 更大的活跃 Bella（created=300）。
///
/// 执行过程：仅对 B 执行 rename_workspace_duplicates。
/// 预期结果：
///   - 正断言：B 的活跃 Bella 分得 `last_builtin`；B 的闲置 Alan 退回 `AgentA`。
///   - 负断言：B 的活跃定义不得退回 `AgentA`。
#[test]
fn rename_workspace_duplicates_assigns_remaining_builtin_to_active_before_idle() {
    let builtins = agent::builtin_agent_names();
    let last_builtin = builtins[builtins.len() - 1].name();
    let temp = tempfile::tempdir().expect("应创建隔离目录");
    let (paths, areas) = setup_areas(&temp, &["a", "b"]);
    let (area_a, area_b) = (&areas[0], &areas[1]);
    let raw_a = unchecked_definitions(&paths, area_a);
    let mut a_bella_id = None;
    for builtin in &builtins[..builtins.len() - 1] {
        let created = raw_a
            .create(&input(builtin.name()))
            .expect("A 应创建内置名");
        set_created_at(&paths, area_a, created.id, 100);
        if builtin.name() == "Bella" {
            a_bella_id = Some(created.id);
        }
    }
    set_active_cards(
        &paths,
        area_a,
        &[(1, a_bella_id.expect("应含 Bella"), "Bella")],
    );

    let raw_b = unchecked_definitions(&paths, area_b);
    let b_idle = raw_b.create(&input("Alan")).expect("B 应创建闲置 Alan");
    let b_active = raw_b
        .create_quick(&input("Bella"))
        .expect("B 应创建活跃 Bella");
    set_created_at(&paths, area_b, b_idle.id, 200);
    set_created_at(&paths, area_b, b_active.id, 300);
    set_active_cards(&paths, area_b, &[(2, b_active.id, "Bella")]);

    let store_b = definitions(&paths, area_b);
    store_b.rename_workspace_duplicates().expect("B 去重应成功");
    let by_id: HashMap<i64, String> = store_b
        .list()
        .expect("应读 B")
        .into_iter()
        .map(|d| (d.id, d.name))
        .collect();
    assert_eq!(
        by_id.get(&b_active.id).map(String::as_str),
        Some(last_builtin),
        "活跃卡片应优先获得最后一个内置名 {last_builtin}，实际 {by_id:?}"
    );
    assert_eq!(
        by_id.get(&b_idle.id).map(String::as_str),
        Some("AgentA"),
        "闲置定义应在内置名耗尽后退回 AgentA，实际 {by_id:?}"
    );
}

/// 场景：双方均无活跃卡片时，已启用且有工作流描述的定义应优先于更早的空壳或已禁用定义保留原名。
///
/// 数据构造：
///   A 持更早（100）的空壳 Alan（workflow=""）与禁用 Bella（enabled=false）。
///   B 持更晚（200）的 Alan（workflow="负责发布"）与启用 Bella（enabled=true）。
///
/// 执行过程：对 B、A 依次执行 rename_workspace_duplicates。
/// 预期结果：
///   - 正断言：B 保留 Alan 与 Bella。
///   - 负断言：A 不再持有 Alan 或 Bella。
#[test]
fn rename_workspace_duplicates_keeps_enabled_and_workflow_over_older_shell() {
    let temp = tempfile::tempdir().expect("应创建隔离目录");
    let (paths, areas) = setup_areas(&temp, &["a", "b"]);
    let (area_a, area_b) = (&areas[0], &areas[1]);
    let raw_a = unchecked_definitions(&paths, area_a);
    let a_alan = raw_a.create(&input("Alan")).expect("A 应建空壳 Alan");
    let a_bella = raw_a.create(&input("Bella")).expect("A 应建 Bella");
    raw_a
        .update(&AgentDefinitionUpdate {
            id: a_bella.id,
            name: "Bella".into(),
            runtime_profile: AgentProfile::Codex,
            workflow_description: "已停用".into(),
            enabled: false,
            sort_order: 0,
        })
        .expect("A 应禁用 Bella");
    set_created_at(&paths, area_a, a_alan.id, 100);
    set_created_at(&paths, area_a, a_bella.id, 100);

    let raw_b = unchecked_definitions(&paths, area_b);
    let b_alan = raw_b
        .create(&NewAgentDefinition {
            name: "Alan".into(),
            runtime_profile: AgentProfile::Codex,
            workflow_description: "负责发布".into(),
        })
        .expect("B 应建有描述 Alan");
    let b_bella = raw_b.create(&input("Bella")).expect("B 应建启用 Bella");
    set_created_at(&paths, area_b, b_alan.id, 200);
    set_created_at(&paths, area_b, b_bella.id, 200);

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
        b_names.contains("Alan") && b_names.contains("Bella"),
        "B 的有描述 Alan 与启用 Bella 应保留，实际 {b_names:?}"
    );
    assert!(
        !a_names.contains("Alan") && !a_names.contains("Bella"),
        "A 的空壳 Alan 与禁用 Bella 必须改名，实际 {a_names:?}"
    );
}

/// 场景：4 个桌面区域并发加载同一工作空间并执行去重时，不得因 TOCTOU 竞态分配出重复名称。
///
/// 数据构造（含关键数值推导）：
///   4 个项目 × 5 个同名内置名 = 20 条定义（其中 15 条需改名，总计 20 <= 30）。
///   用 `Barrier::new(4)` 同步触发 4 线程同时调用 `rename_workspace_duplicates`。
///
/// 执行过程：
///   1. 4 个项目分别绕过 peer 查重创建相同 5 个内置名，created_at 依次为 100..400。
///   2. 4 个线程越过栅栏同时调用去重。
///   3. 汇总全部 20 条定义的 lowercase 名称并重跑检查幂等性。
///
/// 预期结果：
///   - 正断言：4 线程均成功；20 条 lowercase 名称互不重复；项目 0 保留全部 5 个原名。
///   - 负断言：任何两项目不得再持有同名，重跑不得再修改。
#[test]
fn rename_workspace_duplicates_is_safe_under_concurrent_loads() {
    let temp = tempfile::tempdir().expect("应创建隔离目录");
    let (paths, areas) = setup_areas(&temp, &["p0", "p1", "p2", "p3"]);
    let seed = ["Alan", "Bella", "Bruno", "Chloe", "Daisy"];
    let mut stores = Vec::new();
    for (idx, area) in areas.iter().enumerate() {
        let raw = unchecked_definitions(&paths, area);
        let created = (i64::try_from(idx).expect("下标合法") + 1) * 100;
        for name in seed {
            let def = raw.create(&input(name)).expect("应创建初始定义");
            set_created_at(&paths, area, def.id, created);
        }
        stores.push(definitions(&paths, area));
    }

    let barrier = Arc::new(Barrier::new(stores.len()));
    std::thread::scope(|scope| {
        let handles: Vec<_> = stores
            .iter()
            .cloned()
            .map(|store| {
                let barrier = Arc::clone(&barrier);
                scope.spawn(move || {
                    barrier.wait();
                    store.rename_workspace_duplicates()
                })
            })
            .collect();
        for handle in handles {
            handle
                .join()
                .expect("并发去重线程不应 panic")
                .expect("并发去重不应因锁竞争失败");
        }
    });

    let all_names: Vec<String> = stores
        .iter()
        .flat_map(|store| store.list().expect("应读取定义"))
        .map(|d| d.name.to_ascii_lowercase())
        .collect();
    let unique: HashSet<_> = all_names.iter().cloned().collect();
    assert_eq!(all_names.len(), 20, "4 × 5 = 20 条定义应全部保留");
    assert_eq!(
        unique.len(),
        20,
        "并发去重后 20 条定义必须全局唯一，实际 {all_names:?}"
    );
    let p0_names: HashSet<_> = stores[0]
        .list()
        .expect("读项目 0")
        .into_iter()
        .map(|d| d.name)
        .collect();
    for name in seed {
        assert!(p0_names.contains(name), "最早的项目 0 应保留原名 {name}");
    }
    for store in &stores {
        assert!(
            store
                .rename_workspace_duplicates()
                .expect("重跑应成功")
                .is_empty(),
            "并发去重后重跑应幂等"
        );
    }
}

/// 场景：两个项目并发创建同一个名称时，必须串行校验并恰好拒绝一方。
///
/// 数据构造：同工作空间 2 个项目，用 `Barrier::new(2)` 同步创建同名 `Grace`。
/// 执行过程：两线程同时调用 `store.create(&input("Grace"))`。
/// 预期结果：
///   - 正断言：恰好 1 个成功、1 个返回 `AgentNameConflict`。
///   - 负断言：两库合计不得超过 1 条 `Grace`。
#[test]
fn concurrent_cross_project_create_rejects_duplicate_name() {
    let temp = tempfile::tempdir().expect("应创建隔离目录");
    let (paths, areas) = setup_areas(&temp, &["a", "b"]);
    let stores: Vec<_> = areas.iter().map(|a| definitions(&paths, a)).collect();

    let barrier = Arc::new(Barrier::new(2));
    let results: Vec<_> = std::thread::scope(|scope| {
        stores
            .iter()
            .cloned()
            .map(|store| {
                let barrier = Arc::clone(&barrier);
                scope.spawn(move || {
                    barrier.wait();
                    store.create(&input("Grace"))
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().expect("线程不应 panic"))
            .collect()
    });
    let ok_count = results.iter().filter(|r| r.is_ok()).count();
    let conflict_count = results
        .iter()
        .filter(|r| matches!(r, Err(StorageError::AgentNameConflict { .. })))
        .count();
    assert_eq!(ok_count, 1, "并发同名创建应恰好 1 个成功，实际 {results:?}");
    assert_eq!(
        conflict_count, 1,
        "并发同名创建应恰好 1 个报 AgentNameConflict，实际 {results:?}"
    );
}
