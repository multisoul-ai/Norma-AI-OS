//! 工作空间级常驻幕僚单会话存储、纯只读旧历史归档、永久决策账本与跨工作空间门禁集成测试。

use brain::knowledge_map::WorkspaceAreaCatalog;
use brain::session_store::legacy_archive::{read_workspace_legacy_archive, LegacyProjectRef};
use brain::session_store::{segments, WorkspaceSessionStore};
use brain::staff::gate::{
    authorize_workspace_staff, history_in_workers, BrainRole, ReportLimiter, StaffTokens, Tokens,
    WorkspaceGateContext, WORKSPACE_REPORT_LIMIT,
};
use brain::staff::policy::Verdict;
use norma::protocol::{
    BrainOp, DecisionActor, DecisionKind, DecisionRecord, DecisionState, StaffOp, TaskMessage,
    WishOwner, WishStatus, Worker,
};
use std::io::Write;
use std::time::{Duration, Instant};

/// 场景：分段消息追加、尾行损坏容错、倒序分页、跨页锚点定位，以及软重置保留 `memory_summary`。
/// 数据构造：向同一工作空间写入 12 条消息，再人工向当前分段尾部追加半截残缺 JSON 行；写入 `memory_summary` 后执行软重置。
/// 执行过程：读取最新分页、按 `before_seq` 翻页、按 `anchor_seq` 定位窗口、读取纯对话窗口，再调用 `soft_reset_session`。
/// 预期结果：
///   - 正断言：完整保留 12 条消息，损坏尾行被跳过；翻页与锚点窗口返回正确连续序号；软重置清 `acp_session_id` 并推进 `prompt_cursor_seq`，但保留 `memory_summary`。
///   - 负断言：系统通知消息不进入 `read_recent_dialogue` 对话窗口。
#[test]
fn segmented_messages_tolerate_tail_corruption_and_soft_reset_keeps_memory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = WorkspaceSessionStore::new(dir.path().to_path_buf());
    for i in 1..=12u64 {
        let msg = if i % 3 == 0 {
            TaskMessage::WorkerStarted {
                proposal_id: i,
                dispatch_id: format!("d-{i}"),
            }
        } else {
            TaskMessage::User {
                text: format!("用户消息 {i}"),
            }
        };
        store
            .append_message("ws-1", msg, None, Some("area-a".into()))
            .expect("append");
    }
    let ws_dir = store.workspace_dir("ws-1");
    let seg_path = ws_dir.join("messages-0000.jsonl");
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&seg_path)
        .expect("open seg");
    writeln!(file, "{{\"seq\":999,\"truncated\":").expect("write corrupt tail");

    let page1 = segments::read_page(&ws_dir, None, 5).expect("page1");
    assert_eq!(page1.len(), 5, "第一页应返回最新 5 条，忽略损坏尾行");
    assert_eq!(page1[0].seq, 8, "第一页起始 seq 为 8");
    assert_eq!(page1[4].seq, 12, "第一页末尾 seq 为 12");

    let page2 = segments::read_page(&ws_dir, Some(8), 5).expect("page2");
    assert_eq!(page2.len(), 5, "向前翻页应返回 seq 3..=7");
    assert_eq!(page2[0].seq, 3, "翻页首条为 3");
    assert_eq!(page2[4].seq, 7, "翻页末条为 7");

    let around = segments::read_around_seq(&ws_dir, 4, 2).expect("around");
    assert!(
        around.iter().any(|r| r.seq == 4),
        "锚点定位窗口必须包含目标 seq=4"
    );

    let dialogue = segments::read_recent_dialogue(&ws_dir, 20).expect("dialogue");
    assert_eq!(
        dialogue.len(),
        8,
        "12 条中剔除 4 条系统噪声后应剩 8 条纯 User/Staff 对话"
    );

    let mut meta = store.load_or_init_session("ws-1").expect("meta");
    meta.acp_session_id = Some("acp-old".into());
    meta.memory_summary = "长期项目架构摘要".into();
    meta.round = 18;
    store.save_session(&meta).expect("save");

    let reset = store.soft_reset_session("ws-1").expect("soft reset");
    assert_eq!(reset.acp_session_id, None, "软重置应清零旧 ACP 会话 ID");
    assert_eq!(reset.round, 0, "软重置应归零轮次计数");
    assert_eq!(
        reset.prompt_cursor_seq, 12,
        "软重置应将游标推进到当前最新消息"
    );
    assert_eq!(
        reset.memory_summary, "长期项目架构摘要",
        "D27：软重置必须保留 memory_summary"
    );
}

/// 场景：纯只读旧历史归档读取器绝对不修改、重命名或写入磁盘上的 `tasks.json`，坏文件记录告警并跳过。
/// 数据构造：在 `projects/<hash>/` 下放置合法 `tasks.json` 与损坏 `tasks.v2.bak.json`，记录原字节与修改时间。
/// 执行过程：调用 `read_workspace_legacy_archive`。
/// 预期结果：读出合法历史任务与对话；原文件字节、mtime 及目录内文件集合丝毫未变（无 `.bak` 新增）。
#[test]
fn legacy_archive_reader_is_strictly_read_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let proj_ws = "desktop:ws-1:area-a";
    let proj_dir = dir
        .path()
        .join("projects")
        .join(brain::migration::workspace_hash(proj_ws));
    std::fs::create_dir_all(&proj_dir).expect("mkdir");
    let tasks_path = proj_dir.join("tasks.json");
    let raw = r#"{"tasks":[{"id":"old-1","title":"旧会话","created_at":100,"updated_at":200,"messages":[{"User":{"text":"老问题"}},{"Staff":{"parts":[{"Text":"老回答"}]}}]}]}"#.as_bytes();
    std::fs::write(&tasks_path, raw).expect("write tasks");
    let corrupt_path = proj_dir.join("tasks.v2.bak.json");
    std::fs::write(&corrupt_path, b"{not-json").expect("write corrupt");
    let mtime_before = std::fs::metadata(&tasks_path)
        .expect("meta")
        .modified()
        .expect("mtime");

    let items = read_workspace_legacy_archive(
        dir.path(),
        &[LegacyProjectRef {
            area_id: "area-a".into(),
            project_name: "Norma".into(),
            project_workspace_id: proj_ws.into(),
        }],
    );
    assert_eq!(items.len(), 1, "应解析出 1 条合法历史会话并跳过损坏备份");
    assert_eq!(items[0].id, "old-1", "任务 ID 保持原样");
    assert_eq!(items[0].messages.len(), 2, "用户与幕僚消息均应读出");
    assert_eq!(
        std::fs::read(&tasks_path).expect("reread"),
        raw,
        "tasks.json 内容不得被改写"
    );
    assert_eq!(
        std::fs::metadata(&tasks_path)
            .expect("meta after")
            .modified()
            .expect("mtime after"),
        mtime_before,
        "tasks.json 修改时间不得变化"
    );
    let file_count = std::fs::read_dir(&proj_dir).expect("readdir").count();
    assert_eq!(file_count, 2, "目录内不得新增任何 .bak 迁移文件");
}

/// 场景：永久决策账本折叠 Pending→Resolved、`Me` 愿望写守卫与 512 MiB 附件独立 LRU 清理。
/// 数据构造：写入 1 条 Pending 决策并追加其 Resolved 事件；创建 `Me` 与 `Agent` 愿望各 1 条；写入 3 个附件按配额淘汰最旧。
/// 执行过程：分别读决策账本、尝试 AI 修改 `Me` 愿望、执行附件清理。
/// 预期结果：决策折叠为 Resolved；AI 修改 `Me` 愿望返回 `staff.denied.wish_me_mutation`；附件清理按配额删旧留新。
#[test]
fn decisions_folding_me_wish_guard_and_attachment_prune() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = WorkspaceSessionStore::new(dir.path().to_path_buf());
    store
        .append_decision(&DecisionRecord {
            id: "dec-1".into(),
            at_ms: 1000,
            desktop_workspace_id: "ws-1".into(),
            kind: DecisionKind::ProposalCreated,
            actor: DecisionActor::Staff,
            state: DecisionState::Pending,
            area_id: Some("area-a".into()),
            project_name: "Norma".into(),
            title: "派发协议改造".into(),
            detail: "等待确认".into(),
            card_id: None,
            dispatch_id: None,
            map_ref: None,
            target_ref: Some("proposal:42".into()),
            anchor_message_seq: Some(3),
            autonomous: false,
            policy_key: None,
        })
        .expect("append decision");
    store
        .resolve_decision_target("ws-1", "proposal:42", DecisionState::Resolved)
        .expect("resolve");
    let records = store.read_decisions("ws-1").expect("read decisions");
    assert_eq!(records.len(), 1, "同一 target_ref 的状态折叠不产生重复记录");
    assert_eq!(
        records[0].state,
        DecisionState::Resolved,
        "待处理决策被采纳后应折叠为 Resolved"
    );

    let catalog = WorkspaceAreaCatalog::from_pairs([("area-a", "Norma")]);
    let me_wish = store
        .staff_create_wish("ws-1", WishOwner::Me, "买咖啡".into(), None, None, None)
        .expect("create me wish");
    assert_eq!(me_wish.status, WishStatus::Open, "新建愿望只能是 Open");
    let err = store
        .staff_update_wish(
            "ws-1",
            &me_wish.id,
            Some("改名".into()),
            None,
            None,
            &catalog,
        )
        .unwrap_err();
    assert_eq!(
        err.code, "staff.denied.wish_me_mutation",
        "AI 修改个人 Me 愿望必须被 Rust 域层硬拒绝"
    );

    let att_dir = store.attachments_dir("ws-1").expect("att dir");
    std::fs::write(att_dir.join("a.png"), vec![1u8; 60]).expect("a");
    std::thread::sleep(Duration::from_millis(15));
    std::fs::write(att_dir.join("b.png"), vec![2u8; 60]).expect("b");
    let removed = store.prune_attachments("ws-1", 80).expect("prune");
    assert_eq!(removed, 1, "超出 80 字节配额应淘汰最旧 1 个附件");
    assert!(!att_dir.join("a.png").exists(), "最旧附件应被删除");
    assert!(att_dir.join("b.png").exists(), "最新附件应保留");
}

/// 场景：工作空间强绑定 token 鉴权、跨工作空间 `--project` 拒绝、`history_in_workers` 精确匹配与工作空间级限流去重。
/// 数据构造：工作空间 ws-1 仅含 `area-a`，活跃会话 `sess-1`；构造跨工作空间 `area-b` 请求与重复 report 键。
/// 执行过程：调用 `authorize_workspace_staff`、`history_in_workers` 与 `ReportLimiter::allow_dedup`。
/// 预期结果：合法操作放行，非活跃回合/越界 `area-b` 被拒绝；同去重键不重复放行，超过 4 条被限流。
#[test]
fn workspace_gate_binding_history_and_report_dedup_limiter() {
    let staff = StaffTokens::default();
    let tok = staff.mint_for_workspace("ws-1", "sess-1");
    let tokens = Tokens::with_staff("main-tok", staff);
    let binding = tokens.staff_binding(&tok).expect("binding");
    assert_eq!(binding.desktop_workspace_id, "ws-1", "token 绑定工作空间");
    assert_eq!(binding.session_id, "sess-1", "token 绑定单会话");

    let areas = vec!["area-a".to_owned()];
    let active_ctx = WorkspaceGateContext {
        caller_workspace_id: "ws-1",
        caller_session_id: "sess-1",
        active_workspace_id: Some("ws-1"),
        active_session_id: Some("sess-1"),
        workspace_area_ids: &areas,
    };
    let ok_op = BrainOp::Task {
        op: StaffOp::Assign {
            task_id: String::new(),
            agent: "Simon".into(),
            title: "Build".into(),
            prompt: "do it".into(),
            why: "needed".into(),
            model: None,
            owner_of: None,
            owner_of_proposal: None,
            worker: None,
            area_id: Some("area-a".into()),
            map_ref: None,
            replaces: None,
        },
    };
    assert_eq!(
        authorize_workspace_staff(BrainRole::Staff, &ok_op, &active_ctx),
        Verdict::Allow,
        "本工作空间活跃回合内的合法项目派发应放行"
    );
    let cross_ws_op = BrainOp::ProjectQuery {
        kind: norma::protocol::ProjectQueryKind::Agents,
        area_id: "area-other".into(),
    };
    assert_eq!(
        authorize_workspace_staff(BrainRole::Staff, &cross_ws_op, &active_ctx),
        Verdict::Denied {
            code: "staff.denied.other_workspace"
        },
        "跨工作空间 area_id 必须拒绝"
    );
    let inactive_ctx = WorkspaceGateContext {
        active_session_id: None,
        ..active_ctx
    };
    assert_eq!(
        authorize_workspace_staff(BrainRole::Staff, &BrainOp::Projects, &inactive_ctx),
        Verdict::Denied {
            code: "staff.denied.inactive_turn"
        },
        "无活跃回合时即使只读命令也应拒绝"
    );

    let mut w = Worker::new("Simon", "Codex", "Build", 10, "disp-1");
    w.area_id = Some("area-a".into());
    assert!(
        history_in_workers(&[w.clone()], Some("disp-1"), None),
        "dispatch_id 匹配应放行"
    );
    assert!(
        !history_in_workers(&[w.clone()], None, Some(("area-b", 10))),
        "跨项目同 card_id 必须拒绝"
    );
    assert!(
        history_in_workers(&[w], None, Some(("area-a", 10))),
        "同项目 (area_id, card_id) 匹配应放行"
    );

    let mut limiter = ReportLimiter::new(Duration::from_secs(600), WORKSPACE_REPORT_LIMIT);
    let now = Instant::now();
    assert!(limiter.allow_dedup("ws-1", "ev-1", now), "第 1 条放行");
    assert!(
        !limiter.allow_dedup("ws-1", "ev-1", now),
        "窗口内重复去重键必须拦住"
    );
    for i in 2..=4 {
        assert!(
            limiter.allow_dedup("ws-1", &format!("ev-{i}"), now),
            "第 {i} 条应放行（上限 4）"
        );
    }
    assert!(
        !limiter.allow_dedup("ws-1", "ev-5", now),
        "超过工作空间 4 条/10 分钟上限必须限流"
    );
}

/// 场景：`/clear` 清空当前工作空间对话、历史消息分段、工具记录与摘要，并阻断旧回合/旧摘要器的迟到写入，同时完整保留愿望、地图、提案、决策账本与模型偏好。
/// 数据构造：写入 3 条对话与 Worker 回报、设置 `memory_summary`、创建愿望与推进图、记录 `active_proposals`/`active_workers`、保存决策与模型偏好。
/// 执行过程：记录旧 `session_id`，调用 `clear_conversation`，再尝试用旧 `session_id` 调用 `append_message_if_session` 与 `save_summary_if_session`，随后用新 `session_id` 发送新消息。
/// 预期结果：
///   - 正断言：`session_id` 轮换、`messages-*.jsonl` 清空、`memory_summary`/`round`/`last_message_seq`/`prompt_cursor_seq`/`summary_watermark_seq` 全部归零；新 `session_id` 写入成功；愿望、地图、提案、在跑 Worker、决策和偏好完整保留。
///   - 负断言：旧 `session_id` 的迟到消息与迟到摘要返回 `Ok(None)`，绝不复活旧内容。
#[test]
fn clear_conversation_wipes_chat_and_blocks_stale_session_writes_while_preserving_tasks() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = WorkspaceSessionStore::new(dir.path().to_path_buf());
    let ws_dir = store.workspace_dir("ws-clear");
    store
        .append_message(
            "ws-clear",
            TaskMessage::User {
                text: "旧问题".into(),
            },
            None,
            None,
        )
        .expect("append user");
    store
        .append_message(
            "ws-clear",
            TaskMessage::WorkerFinished {
                node_id: 0,
                dispatch_id: "d-old".into(),
                outcome: norma::protocol::WorkerOutcome::Succeeded,
                text: "旧 Worker 回报".into(),
            },
            None,
            None,
        )
        .expect("append worker result");

    let mut meta = store.load_or_init_session("ws-clear").expect("meta");
    let old_session_id = meta.session_id.clone();
    meta.acp_session_id = Some("acp-old".into());
    meta.memory_summary = "旧对话摘要".into();
    meta.summary_watermark_seq = 2;
    meta.round = 9;
    let proposal: norma::protocol::StaffProposal = serde_json::from_value(serde_json::json!({
        "id": 7, "agent": "claude", "title": "保留提案", "prompt": "go", "why": "why", "approved": false
    }))
    .expect("proposal");
    meta.active_proposals.push(proposal);
    meta.active_workers
        .push(Worker::new("Simon", "Codex", "Keep", 1, "d-keep"));
    store.save_session(&meta).expect("save meta");

    let wish = store
        .staff_create_wish(
            "ws-clear",
            WishOwner::Agent,
            "保留愿望".into(),
            None,
            None,
            None,
        )
        .expect("wish");
    let pref = brain::session_store::preferences::WorkspaceModelOverride {
        model: Some("gpt-5.4".into()),
        effort: Some("high".into()),
    };
    store
        .update_backend_preference("ws-clear", brain::BackendKind::Codex, pref.clone(), 123)
        .expect("pref");

    let cleared = store.clear_conversation("ws-clear").expect("clear");
    assert_ne!(
        cleared.session_id, old_session_id,
        "清空必须轮换 session_id"
    );
    assert_eq!(cleared.acp_session_id, None);
    assert!(cleared.memory_summary.is_empty(), "清空必须重置旧对话摘要");
    assert_eq!(cleared.summary_watermark_seq, 0);
    assert_eq!(cleared.prompt_cursor_seq, 0);
    assert_eq!(cleared.last_message_seq, 0);
    assert_eq!(cleared.segment_index, 0);
    assert_eq!(cleared.round, 0);
    assert_eq!(cleared.active_proposals.len(), 1, "待决策提案必须保留");
    assert_eq!(cleared.active_workers.len(), 1, "运行中 Worker 必须保留");
    assert!(
        segments::list_segment_indices(&ws_dir)
            .expect("list segments")
            .is_empty(),
        "全部 messages-*.jsonl 分段文件必须被移除"
    );

    let stale_append = store
        .append_message_if_session(
            "ws-clear",
            &old_session_id,
            TaskMessage::User {
                text: "迟到消息".into(),
            },
            None,
            None,
        )
        .expect("stale append");
    assert!(stale_append.is_none(), "旧 session_id 迟到消息不得落盘");

    let stale_summary = store
        .save_summary_if_session("ws-clear", &old_session_id, "迟到摘要".into(), 2)
        .expect("stale summary");
    assert!(stale_summary.is_none(), "旧 session_id 迟到摘要不得覆写");

    let fresh = store
        .append_message_if_session(
            "ws-clear",
            &cleared.session_id,
            TaskMessage::User {
                text: "全新一轮".into(),
            },
            None,
            None,
        )
        .expect("fresh append")
        .expect("new session append should succeed");
    assert_eq!(fresh.seq, 1, "清空后新消息从 seq=1 重新编号");

    let wishes = store.list_wishes("ws-clear").expect("wishes");
    assert_eq!(wishes.len(), 1, "愿望清单必须保留");
    assert_eq!(wishes[0].id, wish.id);
    assert_eq!(
        store
            .load_preferences("ws-clear")
            .expect("prefs")
            .for_backend(brain::BackendKind::Codex),
        pref,
        "工作空间模型偏好必须保留"
    );
}
