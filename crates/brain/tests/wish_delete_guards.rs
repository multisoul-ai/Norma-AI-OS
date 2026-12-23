use brain::knowledge_map::{NodeStatusUpdate, WorkspaceAreaCatalog};
use brain::session_store::maps::ExpandFogRequest;
use brain::session_store::{WishStoreError, WorkspaceSessionStore};
use norma::protocol::{
    ChartMapPayload, ExpandFogPayload, MapNodeCategory, MapNodeInput, MapNodeRef, MapPatchOp,
    NodeActor, NodeStatus, WishOwner, WishStatus, Worker, WorkerFailure, WorkerPhase,
};

/// 在隔离库中创建一条个人愿望，直接传 Archived 不得绕过专用删除路径，版本和内容均不变。
#[test]
fn status_update_cannot_bypass_delete_protection() {
    let dir = tempfile::tempdir().expect("隔离目录");
    let store = WorkspaceSessionStore::new(dir.path().to_owned());
    let (wish, initial) = store
        .user_create_wish("ws", "个人目标".into(), WishOwner::Me, None, None)
        .expect("创建愿望");
    assert!(
        store
            .user_set_wish_status("ws", &wish.id, WishStatus::Archived)
            .is_err(),
        "完成操作不能直接删除"
    );
    assert_eq!(
        store.list_wishes_versioned("ws").expect("快照"),
        initial,
        "拒绝时不写盘"
    );
}

/// 给 Agent 愿望关联一张测试图，分别模拟图缺失、图损坏、运行记录损坏。
/// 无法确认任务状态时必须拒绝删除，整个愿望文件与删除前逐字节一致。
#[test]
fn unreadable_running_state_keeps_the_wish() {
    for failure in ["missing", "map", "session"] {
        let dir = tempfile::tempdir().expect("隔离目录");
        let store = WorkspaceSessionStore::new(dir.path().to_owned());
        let (mut wish, _) = store
            .user_create_wish("ws", "任务".into(), WishOwner::Agent, None, None)
            .expect("创建愿望");
        wish.map_id = Some("map-a".into());
        let ws = store.workspace_dir("ws");
        let file = ws.join("wishes.json");
        std::fs::write(&file, serde_json::to_vec(&[&wish]).expect("序列化")).expect("写入隔离愿望");
        let before = std::fs::read(&file).expect("删除前");
        if failure == "session" {
            std::fs::create_dir_all(ws.join("maps")).expect("图目录");
            let map = serde_json::json!({"id":"map-a","wish_id":wish.id,"revision":1,
                "destination_id":"dest","nodes":[],"updated_at_ms":1});
            std::fs::write(ws.join("maps/map-a.json"), map.to_string()).expect("写入空闲图");
            assert!(
                store.load_map("ws", "map-a").expect("读图").is_some(),
                "仅会话损坏"
            );

            std::fs::write(ws.join("session.json"), b"{").expect("模拟会话损坏");
        } else if failure == "map" {
            std::fs::create_dir_all(ws.join("maps")).expect("图目录");
            std::fs::write(ws.join("maps/map-a.json"), b"{").expect("模拟地图损坏");
        }
        assert!(
            matches!(
                store.user_archive_wish("ws", &wish.id),
                Err(WishStoreError::Io(_))
            ),
            "{failure} 不得被当作空闲"
        );
        assert_eq!(
            std::fs::read(file).expect("删除后"),
            before,
            "{failure} 必须保留原记录"
        );
    }
}

/// Agent 在确认期间改名，旧弹窗不能删除新内容。重新确认后即使另一项有更新，也可只删本项。
#[test]
fn delete_checks_only_the_confirmed_wish_under_lock() {
    let dir = tempfile::tempdir().expect("隔离目录");
    let store = WorkspaceSessionStore::new(dir.path().to_owned());
    let (old, _) = store
        .user_create_wish("ws", "原标题".into(), WishOwner::Agent, None, None)
        .expect("创建");
    let new = store
        .staff_update_wish(
            "ws",
            &old.id,
            Some("新标题".into()),
            None,
            None,
            &brain::knowledge_map::WorkspaceAreaCatalog::from_pairs([("area", "项目")]),
        )
        .expect("改名");
    assert_eq!(
        store.user_archive_confirmed_wish("ws", &old).unwrap_err(),
        WishStoreError::Changed,
        "拒绝过期确认"
    );
    let (other, _) = store
        .user_create_wish("ws", "另一条".into(), WishOwner::Me, None, None)
        .expect("另一条");
    let (deleted, snap) = store
        .user_archive_confirmed_wish("ws", &new)
        .expect("删除最新内容");
    assert_eq!(deleted.status, WishStatus::Archived, "只删除已确认项");
    assert!(snap.wishes.contains(&other), "保留并发新增项");
}

/// 场景：验证已软删除愿望关联的推进图不再允许 AI 执行 patch、展开迷雾或改节点状态，恢复后重新放行。
/// 数据构造：隔离库内创建 Agent 愿望并建图（含迷雾节点与终点节点），然后软删除该愿望。
/// 执行过程：对已删愿望推进图依次调用 `patch_knowledge_map`、`expand_knowledge_map_fog`、`ai_set_node_status`，随后恢复愿望并重试 patch。
/// 预期结果：删除态下用户节点操作和三类 AI 写操作均返回 `wish.not_found` 且不改动磁盘推进图；恢复后 patch 正常生效。
#[test]
fn ai_map_mutations_reject_archived_wish_until_restored() {
    let dir = tempfile::tempdir().expect("隔离目录");
    let store = WorkspaceSessionStore::new(dir.path().to_owned());
    let catalog = WorkspaceAreaCatalog::from_pairs([("area-a", "Norma")]);
    let (wish, _) = store
        .user_create_wish(
            "ws",
            "带推进图的任务".into(),
            WishOwner::Agent,
            Some("area-a".into()),
            Some("Norma".into()),
        )
        .expect("创建愿望");
    let payload = ChartMapPayload {
        destination_summary: "完成交付".into(),
        notes: String::new(),
        area_id: Some("area-a".into()),
        nodes: vec![
            MapNodeInput {
                id: "fog1".into(),
                title: "未知项".into(),
                question_or_goal: "待调研".into(),
                category: MapNodeCategory::Fog,
                actor: NodeActor::Ai,
                area_id: Some("area-a".into()),
                blocked_by: vec![],
            },
            MapNodeInput {
                id: "dest".into(),
                title: "终点".into(),
                question_or_goal: "交付".into(),
                category: MapNodeCategory::Destination,
                actor: NodeActor::Hitl,
                area_id: Some("area-a".into()),
                blocked_by: vec!["fog1".into()],
            },
        ],
    };
    let (map, _) = store
        .create_knowledge_map("ws", &wish.id, payload, &catalog, None)
        .expect("建图");
    store.user_archive_wish("ws", &wish.id).expect("软删除愿望");

    let get_err = store
        .load_active_map("ws", &map.id)
        .expect_err("已删愿望不可被 AI 读回推进图");
    assert_eq!(
        get_err.code, "wish.not_found",
        "load_active_map 应返回 wish.not_found"
    );

    let patch_err = store
        .patch_knowledge_map(
            "ws",
            &map.id,
            map.revision,
            vec![MapPatchOp::SetNotes {
                notes: "绕过".into(),
            }],
            &catalog,
            None,
        )
        .expect_err("已删愿望不可 patch 推进图");
    assert_eq!(
        patch_err.code, "wish.not_found",
        "patch 应返回 wish.not_found"
    );

    let fog_err = store
        .expand_knowledge_map_fog(ExpandFogRequest {
            desktop_workspace_id: "ws",
            map_id: &map.id,
            expected_revision: map.revision,
            fog_node_id: "fog1",
            payload: ExpandFogPayload {
                nodes: vec![],
                exit_node_ids: vec![],
                resolution_summary: Some("结论".into()),
            },
            catalog: &catalog,
            anchor_seq: None,
        })
        .expect_err("已删愿望不可展开迷雾");
    assert_eq!(
        fog_err.code, "wish.not_found",
        "expand_fog 应返回 wish.not_found"
    );

    let status_err = store
        .ai_set_node_status(
            "ws",
            &map.id,
            NodeStatusUpdate {
                expected_revision: map.revision,
                node_id: "fog1".into(),
                status: NodeStatus::Running,
                summary: None,
                artifact_refs: vec![],
                reason: None,
                now_ms: 200,
                anchor_seq: None,
            },
        )
        .expect_err("已删愿望不可改节点状态");
    assert_eq!(
        status_err.code, "wish.not_found",
        "set_node_status 应返回 wish.not_found"
    );

    for result in [
        store.user_complete_map_node("ws", &map.id, "dest", None),
        store.user_exclude_map_node("ws", &map.id, "fog1", None),
        store.user_restore_map_node("ws", &wish.id, "fog1"),
    ] {
        assert_eq!(
            result.expect_err("历史入口不可编辑已删图").code,
            "wish.not_found",
            "人工操作与 AI 操作同样受保护"
        );
    }
    let still = store
        .load_map("ws", &map.id)
        .expect("读图")
        .expect("图保留");
    assert_eq!(
        still.revision, map.revision,
        "被拦截的 AI 写操作不得改变推进图版本"
    );

    store.user_restore_wish("ws", &wish.id).expect("恢复愿望");
    assert_eq!(
        store
            .load_active_map("ws", &map.id)
            .expect("恢复后可重新读取推进图")
            .id,
        map.id,
        "恢复后 load_active_map 应返回原推进图"
    );
    let (patched, _) = store
        .patch_knowledge_map(
            "ws",
            &map.id,
            map.revision,
            vec![MapPatchOp::SetNotes {
                notes: "恢复后可改".into(),
            }],
            &catalog,
            None,
        )
        .expect("恢复愿望后 AI patch 应重新生效");
    assert_eq!(patched.notes, "恢复后可改", "恢复后推进图应正常更新");
}

/// 场景：验证重启失效（`Restarted`）的旧 Worker 不会永久锁死删除，而 `Unconfirmed` 仍受保护。
/// 数据构造：隔离库内建愿望与空闲推进图，在 `session.json` 中依次写入 `Unconfirmed` 与 `Restarted` Worker。
/// 执行过程：分别调用 `user_archive_wish`。
/// 预期结果：`Unconfirmed` 阶段返回 `RunningProtected`；改为 `Restarted` 后允许软删除。
#[test]
fn restarted_worker_does_not_permanently_block_wish_delete() {
    let dir = tempfile::tempdir().expect("隔离目录");
    let store = WorkspaceSessionStore::new(dir.path().to_owned());
    let catalog = WorkspaceAreaCatalog::from_pairs([("area-a", "Norma")]);
    let (wish, _) = store
        .user_create_wish(
            "ws",
            "重启后待清理任务".into(),
            WishOwner::Agent,
            Some("area-a".into()),
            Some("Norma".into()),
        )
        .expect("创建愿望");
    let payload = ChartMapPayload {
        destination_summary: "交付".into(),
        notes: String::new(),
        area_id: Some("area-a".into()),
        nodes: vec![MapNodeInput {
            id: "dest".into(),
            title: "终点".into(),
            question_or_goal: "交付".into(),
            category: MapNodeCategory::Destination,
            actor: NodeActor::Hitl,
            area_id: Some("area-a".into()),
            blocked_by: vec![],
        }],
    };
    let (map, _) = store
        .create_knowledge_map("ws", &wish.id, payload, &catalog, None)
        .expect("建图");

    let mut worker = Worker::new("Simon", "claude", "task", 1, "d-restart");
    worker.map_ref = Some(MapNodeRef {
        map_id: map.id.clone(),
        node_id: "dest".into(),
    });
    worker.phase = WorkerPhase::Failed(WorkerFailure::Unconfirmed);
    let mut meta = store.load_or_init_session("ws").expect("初始化会话");
    meta.active_workers = vec![worker.clone()];
    store.save_session(&meta).expect("保存 Unconfirmed 会话");
    assert_eq!(
        store.user_archive_wish("ws", &wish.id).unwrap_err(),
        WishStoreError::RunningProtected,
        "投递未确认阶段仍应保护愿望不被误删"
    );

    worker.phase = WorkerPhase::Failed(WorkerFailure::Restarted);
    meta.active_workers = vec![worker];
    store.save_session(&meta).expect("保存 Restarted 会话");
    let (deleted, _) = store
        .user_archive_wish("ws", &wish.id)
        .expect("重启失效的旧 Worker 不得永久阻塞删除");
    assert_eq!(deleted.status, WishStatus::Archived, "应成功软删除");
}

/// 场景：验证旧版 `wishes.json` 缺少 `previous_status` 字段时反序列化兼容，且恢复默认回到 `Open` 并保留 `map_id`。
/// 数据构造：直接写入不含 `previous_status` 键的已删除愿望 JSON 到隔离目录。
/// 执行过程：读取愿望列表并调用 `user_restore_wish`。
/// 预期结果：反序列化 `previous_status == None`，恢复后变为 `WishStatus::Open` 且 `map_id` 不丢失。
#[test]
fn legacy_archived_wish_without_previous_status_restores_to_open() {
    let dir = tempfile::tempdir().expect("隔离目录");
    let store = WorkspaceSessionStore::new(dir.path().to_owned());
    let ws_dir = store.workspace_dir("ws");
    std::fs::create_dir_all(&ws_dir).expect("创建隔离目录");
    let legacy = serde_json::json!([{
        "id": "w-legacy",
        "title": "旧版已归档愿望",
        "owner": "agent",
        "created_by": "user",
        "status": "archived",
        "map_id": "map-legacy",
        "created_at_ms": 100,
        "updated_at_ms": 200
    }]);
    std::fs::write(ws_dir.join("wishes.json"), legacy.to_string()).expect("写入旧版 JSON");

    let list = store.list_wishes("ws").expect("兼容旧格式读取");
    assert_eq!(list.len(), 1, "应读出 1 条旧记录");
    assert_eq!(
        list[0].previous_status, None,
        "缺省 previous_status 应为 None"
    );

    let (restored, _) = store
        .user_restore_wish("ws", "w-legacy")
        .expect("恢复旧归档愿望");
    assert_eq!(
        restored.status,
        WishStatus::Open,
        "无 previous_status 时应默认恢复为 Open"
    );
    assert_eq!(
        restored.map_id.as_deref(),
        Some("map-legacy"),
        "恢复后必须保留原 map_id"
    );
}

/// 归属按钮连续点击两次应回到个人项，保留项目与完成状态。删除后再点击不得复活或改写记录。
#[test]
fn owner_toggle_is_serial_and_cannot_change_archived_wishes() {
    let dir = tempfile::tempdir().expect("隔离目录");
    let store = WorkspaceSessionStore::new(dir.path().to_owned());
    let (wish, _) = store
        .user_create_wish("ws", "复盘".into(), WishOwner::Me, Some("p".into()), None)
        .expect("创建个人愿望");
    let (_, initial) = store
        .user_set_wish_status("ws", &wish.id, WishStatus::Done)
        .expect("完成愿望");
    let (agent, changed) = store
        .user_toggle_wish_owner("ws", &wish.id)
        .expect("转交 Agent");
    assert_eq!(agent.owner, WishOwner::Agent, "归属改为 Agent");
    assert_eq!(agent.status, WishStatus::Done, "完成状态保留");
    assert_eq!(agent.area_id.as_deref(), Some("p"), "不改变项目");
    assert_eq!(changed.version, initial.version + 1, "一次变更只递增一次");
    store
        .user_toggle_wish_owner("ws", &wish.id)
        .expect("交还个人");
    assert_eq!(
        store.list_wishes("ws").expect("重新读取")[0].owner,
        WishOwner::Me,
        "第二次切换以落盘归属为准"
    );
    let (_, archived) = store.user_archive_wish("ws", &wish.id).expect("归档");
    assert_eq!(
        store.user_toggle_wish_owner("ws", &wish.id),
        Err(WishStoreError::AlreadyDeleted),
        "归档后拒绝切换"
    );
    assert_eq!(
        store.list_wishes_versioned("ws").expect("快照"),
        archived,
        "拒绝时不写盘"
    );
}
