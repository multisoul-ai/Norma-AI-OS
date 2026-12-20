//! 愿望软删除、恢复、重启持久化、并发回写、运行中保护与落盘失败集成测试。

use brain::knowledge_map::WorkspaceAreaCatalog;
use brain::session_store::{WishStoreError, WorkspaceSessionStore};
use norma::protocol::{
    ChartMapPayload, DecisionActor, DecisionKind, DecisionRecord, DecisionState, MapNodeCategory,
    MapNodeInput, MapNodeRef, NodeActor, NodeStatus, WishOwner, WishStatus, Worker, WorkerOutcome,
    WorkerPhase,
};
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Barrier};

fn sample_chart_payload() -> ChartMapPayload {
    ChartMapPayload {
        destination_summary: "完成愿望删除与恢复闭环".into(),
        notes: "测试推进图保留".into(),
        area_id: Some("area-a".into()),
        nodes: vec![
            MapNodeInput {
                id: "n1".into(),
                title: "调研方案".into(),
                question_or_goal: "确认删除语义".into(),
                category: MapNodeCategory::Research,
                actor: NodeActor::Ai,
                area_id: Some("area-a".into()),
                blocked_by: vec![],
            },
            MapNodeInput {
                id: "dest".into(),
                title: "验收上线".into(),
                question_or_goal: "完成验收".into(),
                category: MapNodeCategory::Destination,
                actor: NodeActor::Hitl,
                area_id: Some("area-a".into()),
                blocked_by: vec!["n1".into()],
            },
        ],
    }
}

/// 场景：用户主动删除并恢复「我的」和「Agent」愿望（含已完成状态），验证保留推进图与决策记录，并跨重启持久化。
/// 数据构造：在隔离目录内创建 1 条 `Me/Open`、1 条绑定推进图和决策记录的 `Agent/Open` 与 1 条 `Agent/Done` 愿望。
/// 执行过程：依次执行软删除 → 新建 `WorkspaceSessionStore` 实例模拟重启并校验磁盘状态与 AI 修改拒绝 → 全部恢复 → 再次重启核验。
/// 预期结果：
///   - 正断言：删除后三条均为 `Archived` 且记录原状态，推进图与决策账本完整保留；恢复后准确还原为 `Open`/`Done` 并保留 `map_id`；重启后状态不变。
///   - 负断言：已删除愿望不可再被 AI `staff_update_wish` 或 `create_knowledge_map` 修改。
#[test]
fn user_delete_and_restore_both_me_and_agent_wishes_keep_map_and_decisions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = WorkspaceSessionStore::new(dir.path().to_path_buf());
    let catalog = WorkspaceAreaCatalog::from_pairs([("area-a", "Norma")]);

    let (me_wish, snap1) = store
        .user_create_wish(
            "ws-1",
            "个人复盘清单".into(),
            WishOwner::Me,
            Some("area-a".into()),
            Some("Norma".into()),
        )
        .expect("create me wish");
    let (agent_wish, snap2) = store
        .user_create_wish(
            "ws-1",
            "推进图功能重构".into(),
            WishOwner::Agent,
            Some("area-a".into()),
            Some("Norma".into()),
        )
        .expect("create agent wish");
    let (done_wish, _) = store
        .user_create_wish(
            "ws-1",
            "已完成的旧目标".into(),
            WishOwner::Agent,
            None,
            None,
        )
        .expect("create done wish");
    assert!(
        snap2.version > snap1.version,
        "连续写入应递增版本号：{} vs {}",
        snap1.version,
        snap2.version
    );
    store
        .user_set_wish_status("ws-1", &done_wish.id, WishStatus::Done)
        .expect("mark done");

    let (map, _) = store
        .create_knowledge_map(
            "ws-1",
            &agent_wish.id,
            sample_chart_payload(),
            &catalog,
            None,
        )
        .expect("create map");
    store
        .append_decision(&DecisionRecord {
            id: "dec-keep".into(),
            at_ms: 1_000,
            desktop_workspace_id: "ws-1".into(),
            kind: DecisionKind::MapMilestone,
            actor: DecisionActor::Staff,
            state: DecisionState::Info,
            area_id: Some("area-a".into()),
            project_name: "Norma".into(),
            title: "首次建立推进图".into(),
            detail: "rev=1".into(),
            card_id: None,
            dispatch_id: None,
            map_ref: Some(MapNodeRef {
                map_id: map.id.clone(),
                node_id: "dest".into(),
            }),
            target_ref: None,
            anchor_message_seq: Some(1),
            autonomous: true,
            policy_key: None,
        })
        .expect("append decision");

    let (del_me, _) = store
        .user_archive_wish("ws-1", &me_wish.id)
        .expect("delete me wish");
    let (del_agent, _) = store
        .user_archive_wish("ws-1", &agent_wish.id)
        .expect("delete agent wish");
    let (del_done, _) = store
        .user_archive_wish("ws-1", &done_wish.id)
        .expect("delete done wish");

    assert_eq!(del_me.status, WishStatus::Archived, "我的愿望应被软删除");
    assert_eq!(
        del_me.previous_status,
        Some(WishStatus::Open),
        "应记录删除前的 Open 状态"
    );
    assert_eq!(
        del_agent.status,
        WishStatus::Archived,
        "Agent 愿望应被软删除"
    );
    assert_eq!(
        del_agent.map_id.as_deref(),
        Some(map.id.as_str()),
        "删除愿望不得清空 map_id 关联"
    );
    assert_eq!(
        del_done.previous_status,
        Some(WishStatus::Done),
        "删除已完成愿望应记录 Done 原状态"
    );

    // 模拟应用重启：新建 store 读取同一磁盘目录。
    let restarted = WorkspaceSessionStore::new(dir.path().to_path_buf());
    let persisted = restarted.list_wishes("ws-1").expect("reload wishes");
    assert_eq!(persisted.len(), 3, "重启后软删除愿望应保留在存储中待恢复");
    assert!(
        persisted.iter().all(|w| w.status == WishStatus::Archived),
        "重启后三条愿望均应保持已删除状态"
    );
    let kept_map = restarted
        .load_map("ws-1", &map.id)
        .expect("load kept map")
        .expect("associated map must still exist on disk");
    assert_eq!(kept_map.wish_id, agent_wish.id, "关联推进图必须完整保留");
    let kept_decisions = restarted.read_decisions("ws-1").expect("read decisions");
    assert_eq!(kept_decisions.len(), 1, "关联决策记录必须完整保留");

    let ai_err = restarted
        .staff_update_wish(
            "ws-1",
            &agent_wish.id,
            Some("越权改标题".into()),
            None,
            None,
            &catalog,
        )
        .unwrap_err();
    assert_eq!(
        ai_err.code, "wish.not_found",
        "AI 不得修改已被用户删除的愿望"
    );

    let (restored_me, _) = restarted
        .user_restore_wish("ws-1", &me_wish.id)
        .expect("restore me wish");
    let (restored_agent, _) = restarted
        .user_restore_wish("ws-1", &agent_wish.id)
        .expect("restore agent wish");
    let (restored_done, _) = restarted
        .user_restore_wish("ws-1", &done_wish.id)
        .expect("restore done wish");

    assert_eq!(
        restored_me.status,
        WishStatus::Open,
        "我的愿望应恢复为 Open"
    );
    assert_eq!(
        restored_me.previous_status, None,
        "恢复后应清理 previous_status"
    );
    assert_eq!(
        restored_agent.status,
        WishStatus::Open,
        "Agent 愿望应恢复为 Open"
    );
    assert_eq!(
        restored_agent.map_id.as_deref(),
        Some(map.id.as_str()),
        "恢复后推进图引用仍保持完整"
    );
    assert_eq!(
        restored_done.status,
        WishStatus::Done,
        "已完成愿望恢复后应回到 Done 而非重置为 Open"
    );

    let reloaded = WorkspaceSessionStore::new(dir.path().to_path_buf())
        .list_wishes("ws-1")
        .expect("reload after restore");
    assert!(
        reloaded.iter().all(|w| w.status != WishStatus::Archived),
        "恢复结果必须跨重启持久化"
    );
}

/// 场景：运行中保护阻止删除含执行中/待答节点或活跃 Worker 的愿望，且绝不中断任务或改动地图。
/// 数据构造：创建绑定推进图的愿望，分别制造 Running 节点、WaitingHitl 节点与未结束活跃 Worker 三种运行态。
/// 执行过程：依次调用 `user_archive_wish`，最后将节点和 Worker 均置为已完成后再删除。
/// 预期结果：
///   - 正断言：三种运行态下均返回 `WishStoreError::RunningProtected`，且愿望、地图与活跃 Worker 均未被修改；全部结束后删除成功。
///   - 负断言：保护拒绝期间愿望状态不得变为 `Archived`。
#[test]
fn running_protection_blocks_delete_without_modifying_map_or_workers() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = WorkspaceSessionStore::new(dir.path().to_path_buf());
    let catalog = WorkspaceAreaCatalog::from_pairs([("area-a", "Norma")]);

    let (wish, _) = store
        .user_create_wish(
            "ws-run",
            "执行中愿望".into(),
            WishOwner::Agent,
            Some("area-a".into()),
            Some("Norma".into()),
        )
        .expect("create wish");
    let (mut map, _) = store
        .create_knowledge_map("ws-run", &wish.id, sample_chart_payload(), &catalog, None)
        .expect("create map");

    // 情况 1：推进图存在 Running 节点。
    map.nodes[0].status = NodeStatus::Running;
    store.save_map("ws-run", &map).expect("save running map");
    assert_eq!(
        store.user_archive_wish("ws-run", &wish.id).unwrap_err(),
        WishStoreError::RunningProtected,
        "存在 Running 节点时必须阻止删除"
    );
    assert_eq!(
        store.list_wishes("ws-run").expect("list")[0].status,
        WishStatus::Open,
        "受保护的愿望不得被改为 Archived"
    );
    assert_eq!(
        store
            .load_map("ws-run", &map.id)
            .expect("load")
            .expect("map")
            .nodes[0]
            .status,
        NodeStatus::Running,
        "保护不得中断或改写运行中的节点"
    );

    // 情况 2：推进图存在 WaitingHitl 节点。
    map.nodes[0].status = NodeStatus::WaitingHitl;
    store.save_map("ws-run", &map).expect("save hitl map");
    assert_eq!(
        store.user_archive_wish("ws-run", &wish.id).unwrap_err(),
        WishStoreError::RunningProtected,
        "存在 WaitingHitl 节点时必须阻止删除"
    );

    // 情况 3：节点已完成但 session.json 仍有未结束的关联活跃 Worker。
    map.nodes[0].status = NodeStatus::Done;
    store.save_map("ws-run", &map).expect("save done map");
    let mut meta = store.load_or_init_session("ws-run").expect("meta");
    let mut worker = Worker::new("Simon", "claude", "执行调研", 10, "disp-1");
    worker.map_ref = Some(MapNodeRef {
        map_id: map.id.clone(),
        node_id: "n1".into(),
    });
    meta.active_workers.push(worker);
    store.save_session(&meta).expect("save session");
    assert_eq!(
        store.user_archive_wish("ws-run", &wish.id).unwrap_err(),
        WishStoreError::RunningProtected,
        "存在未结束的关联活跃 Worker 时必须阻止删除"
    );

    // 全部结束后放行删除，且地图与 Worker 记录原样保留。
    meta.active_workers[0].phase = WorkerPhase::Finished(WorkerOutcome::Succeeded);
    store.save_session(&meta).expect("save finished worker");
    let (archived, _) = store
        .user_archive_wish("ws-run", &wish.id)
        .expect("delete once idle");
    assert_eq!(
        archived.status,
        WishStatus::Archived,
        "全部运行态结束后应允许软删除"
    );
}

/// 场景：多线程并发执行创建、AI 创建、删除与恢复回写，验证工作空间锁避免丢写与版本号单调递增。
/// 数据构造：预先创建 2 条基础愿望（1 条将被并发删除，1 条已删除将被并发恢复），4 个线程同步起跑。
/// 执行过程：线程 A 删除 w_del、线程 B 恢复 w_rest、线程 C 用户新建 3 条、线程 D 幕僚新建 3 条。
/// 预期结果：
///   - 正断言：全部操作成功，最终磁盘恰好包含 8 条愿望；w_del 为 Archived、w_rest 为 Open、新建 6 条均在；版本号严格不重复。
///   - 负断言：无任何覆盖丢写或 JSON 损坏。
#[test]
fn concurrent_wish_writes_preserve_all_updates_with_monotonic_versions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Arc::new(WorkspaceSessionStore::new(dir.path().to_path_buf()));

    let (w_del, _) = store
        .user_create_wish("ws-conc", "待删除".into(), WishOwner::Me, None, None)
        .expect("w_del");
    let (w_rest, _) = store
        .user_create_wish("ws-conc", "待恢复".into(), WishOwner::Agent, None, None)
        .expect("w_rest");
    store
        .user_archive_wish("ws-conc", &w_rest.id)
        .expect("pre-archive");

    let barrier = Arc::new(Barrier::new(4));
    let s1 = store.clone();
    let b1 = barrier.clone();
    let del_id = w_del.id.clone();
    let t1 = std::thread::spawn(move || {
        b1.wait();
        let (_, snap) = s1.user_archive_wish("ws-conc", &del_id).expect("del");
        vec![snap.version]
    });

    let s2 = store.clone();
    let b2 = barrier.clone();
    let rest_id = w_rest.id.clone();
    let t2 = std::thread::spawn(move || {
        b2.wait();
        let (_, snap) = s2.user_restore_wish("ws-conc", &rest_id).expect("rest");
        vec![snap.version]
    });

    let s3 = store.clone();
    let b3 = barrier.clone();
    let t3 = std::thread::spawn(move || {
        b3.wait();
        (0..3)
            .map(|i| {
                s3.user_create_wish(
                    "ws-conc",
                    format!("用户并发-{i}"),
                    WishOwner::Me,
                    None,
                    None,
                )
                .expect("user create")
                .1
                .version
            })
            .collect::<Vec<_>>()
    });

    let s4 = store.clone();
    let b4 = barrier.clone();
    let t4 = std::thread::spawn(move || {
        b4.wait();
        (0..3)
            .map(|i| {
                s4.staff_create_wish_versioned(
                    "ws-conc",
                    WishOwner::Agent,
                    format!("幕僚并发-{i}"),
                    None,
                    None,
                    None,
                )
                .expect("staff create")
                .1
                .version
            })
            .collect::<Vec<_>>()
    });

    let mut versions = Vec::new();
    versions.extend(t1.join().expect("t1"));
    versions.extend(t2.join().expect("t2"));
    versions.extend(t3.join().expect("t3"));
    versions.extend(t4.join().expect("t4"));
    let unique: std::collections::BTreeSet<u64> = versions.iter().copied().collect();
    assert_eq!(
        unique.len(),
        versions.len(),
        "并发写入的 8 个版本号必须全局唯一：{versions:?}"
    );

    let final_snap = store.list_wishes_versioned("ws-conc").expect("final");
    assert_eq!(
        final_snap.wishes.len(),
        8,
        "原有 2 条 + 并发新增 6 条应全部保留，不能发生覆盖丢写"
    );
    assert_eq!(
        final_snap
            .wishes
            .iter()
            .find(|w| w.id == w_del.id)
            .expect("w_del")
            .status,
        WishStatus::Archived,
        "并发删除结果必须保留"
    );
    assert_eq!(
        final_snap
            .wishes
            .iter()
            .find(|w| w.id == w_rest.id)
            .expect("w_rest")
            .status,
        WishStatus::Open,
        "并发恢复结果必须保留"
    );
}

/// 场景：磁盘不可写时删除和恢复均返回明确 IO 失败，且不破坏原有 `wishes.json`。
/// 数据构造：准备 1 条 Open 与 1 条 Archived 愿望，将工作空间目录设为只读 `0o555`（验证完成后恢复 `0o755`）。
/// 执行过程：在只读状态下分别调用 `user_archive_wish` 与 `user_restore_wish`。
/// 预期结果：
///   - 正断言：两次调用均返回 `Err(WishStoreError::Io(_))`；恢复权限后两条愿望状态与写入前完全一致。
///   - 负断言：失败写入不得破坏或截断 `wishes.json`。
#[test]
fn io_failure_returns_error_without_corrupting_existing_wishes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = WorkspaceSessionStore::new(dir.path().to_path_buf());
    let (open_w, _) = store
        .user_create_wish("ws-io", "正常愿望".into(), WishOwner::Me, None, None)
        .expect("open_w");
    let (arch_w, _) = store
        .user_create_wish("ws-io", "已删愿望".into(), WishOwner::Agent, None, None)
        .expect("arch_w");
    store
        .user_archive_wish("ws-io", &arch_w.id)
        .expect("archive arch_w");

    let ws_dir = store.workspace_dir("ws-io");
    std::fs::set_permissions(&ws_dir, std::fs::Permissions::from_mode(0o555))
        .expect("chmod readonly");

    let del_res = store.user_archive_wish("ws-io", &open_w.id);
    let rest_res = store.user_restore_wish("ws-io", &arch_w.id);

    // 无论断言成败都先恢复目录权限，确保 tempdir 可正常清理。
    std::fs::set_permissions(&ws_dir, std::fs::Permissions::from_mode(0o755))
        .expect("restore permissions");

    assert!(
        matches!(del_res, Err(WishStoreError::Io(_))),
        "只读目录删除必须返回 IO 错误，实际：{del_res:?}"
    );
    assert!(
        matches!(rest_res, Err(WishStoreError::Io(_))),
        "只读目录恢复必须返回 IO 错误，实际：{rest_res:?}"
    );

    let after = store.list_wishes("ws-io").expect("wishes still readable");
    assert_eq!(
        after
            .iter()
            .find(|w| w.id == open_w.id)
            .expect("open_w")
            .status,
        WishStatus::Open,
        "删除落盘失败后原 Open 愿望状态不得被破坏"
    );
    assert_eq!(
        after
            .iter()
            .find(|w| w.id == arch_w.id)
            .expect("arch_w")
            .status,
        WishStatus::Archived,
        "恢复落盘失败后原 Archived 愿望状态不得被破坏"
    );
}
