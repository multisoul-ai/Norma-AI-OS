use super::*;
use crate::knowledge_map::{create_map, WorkspaceAreaCatalog};
use norma::protocol::{
    ChartMapPayload, MapNodeInput, NodeActor, StaffReply, WishCreator, WishOwner,
};

fn sample_meta() -> StaffSessionMeta {
    StaffSessionMeta {
        session_id: "sess-1".into(),
        desktop_workspace_id: "ws-1".into(),
        acp_session_id: None,
        memory_summary: "既有长期背景摘要".into(),
        summary_watermark_seq: 0,
        prompt_cursor_seq: 0,
        last_message_seq: 2,
        segment_index: 0,
        round: 1,
        active_proposals: vec![],
        active_workers: vec![],
        active_questions: vec![],
        policy_overrides: vec![],
        updated_at_ms: 0,
    }
}

/// 场景：新会话注入低分辨率愿望索引与单张聚焦地图全貌，续轮仅按单调 `seq` 发送新增消息，并展开 `MessageIntent`。
/// 数据构造：2 个项目（含 1 个休眠项目）、2 条带地图愿望；分别用全量和增量展开 ChartMap，再追加 AI 自回复与用户新消息。
/// 预期结果：
///   - 正断言：第 1 轮含休眠项目、`memory_summary`、两张图的低分辨率索引但仅 1 张完整 `focused_map`；第 2 轮仅含 seq=3 新消息，不回灌 AI 自回复。
///   - 负断言：未聚焦地图的内部详情节点不内联进 `focused_map`；合并唤醒存在用户输入时升级为 User 且停止生成可归还队列。
#[test]
fn workspace_prompt_injects_low_res_index_single_focused_map_and_seq_delta() {
    let catalog = WorkspaceAreaCatalog::from_pairs([("a1", "OS"), ("a2", "iOS")]);
    let (map1, _) = create_map(
        "m1",
        "w1",
        ChartMapPayload {
            area_id: Some("a1".into()),
            destination_summary: "交付地图 1".into(),
            notes: "地图1专属说明".into(),
            nodes: vec![
                MapNodeInput {
                    id: "n1".into(),
                    title: "调研1".into(),
                    question_or_goal: "详情1".into(),
                    category: MapNodeCategory::Research,
                    actor: NodeActor::Ai,
                    area_id: None,
                    blocked_by: vec![],
                },
                MapNodeInput {
                    id: "dest1".into(),
                    title: "终点1".into(),
                    question_or_goal: "验收1".into(),
                    category: MapNodeCategory::Destination,
                    actor: NodeActor::Hitl,
                    area_id: None,
                    blocked_by: vec!["n1".into()],
                },
            ],
        },
        &catalog,
        100,
        None,
    )
    .expect("map1");
    let (map2, _) = create_map(
        "m2",
        "w2",
        ChartMapPayload {
            area_id: Some("a2".into()),
            destination_summary: "交付地图 2".into(),
            notes: "UNFOCUSED_SECRET_NOTES".into(),
            nodes: vec![MapNodeInput {
                id: "dest2".into(),
                title: "终点2".into(),
                question_or_goal: "验收2".into(),
                category: MapNodeCategory::Destination,
                actor: NodeActor::Hitl,
                area_id: None,
                blocked_by: vec![],
            }],
        },
        &catalog,
        100,
        None,
    )
    .expect("map2");
    let wishes = vec![
        Wish {
            id: "w1".into(),
            title: "愿望一".into(),
            note: None,
            owner: WishOwner::Agent,
            created_by: WishCreator::User,
            area_id: Some("a1".into()),
            project_name_snapshot: Some("OS".into()),
            status: WishStatus::Open,
            previous_status: None,
            map_id: Some("m1".into()),
            created_at_ms: 1,
            updated_at_ms: 1,
        },
        Wish {
            id: "w2".into(),
            title: "愿望二".into(),
            note: None,
            owner: WishOwner::Agent,
            created_by: WishCreator::User,
            area_id: Some("a2".into()),
            project_name_snapshot: Some("iOS".into()),
            status: WishStatus::Open,
            previous_status: None,
            map_id: Some("m2".into()),
            created_at_ms: 1,
            updated_at_ms: 1,
        },
    ];
    let projects = vec![
        WorkspaceProjectSummary {
            area_id: "a1".into(),
            name: "OS".into(),
            root: "/p/os".into(),
            loaded: true,
            active_workers: 1,
            pending_questions: 0,
        },
        WorkspaceProjectSummary {
            area_id: "a2".into(),
            name: "iOS".into(),
            root: "/p/ios".into(),
            loaded: false,
            active_workers: 0,
            pending_questions: 0,
        },
    ];
    let meta = sample_meta();
    let mut records = vec![SessionMessageRecord {
        seq: 1,
        at_ms: 10,
        message: TaskMessage::User {
            text: "请拆解愿望一".into(),
        },
        intent: Some(MessageIntent::ChartMap {
            wish_id: "w1".into(),
        }),
        area_id: Some("a1".into()),
    }];
    // 保留聊天记录和图，但已删愿望的上次建图请求不能再驱动自动推进。
    let mut archived = wishes.clone();
    archived[0].status = WishStatus::Archived;
    let hidden = WorkspacePromptInput {
        meta: &meta,
        projects: &projects,
        wishes: &archived,
        maps: std::slice::from_ref(&map1),
        focused_map_id: Some("m1"),
        recent_records: &records,
        norma_bin: Path::new("/bin/norma"),
    };
    assert!(
        super::resolve_focused_map_id(&hidden).is_none(),
        "已删图不可自动聚焦"
    );
    assert!(
        super::latest_intent_guidance(&hidden, 0).is_none(),
        "不能再要求建图"
    );
    let (full, cursor) = {
        let input = WorkspacePromptInput {
            meta: &meta,
            projects: &projects,
            wishes: &wishes,
            maps: &[map1.clone(), map2.clone()],
            focused_map_id: None,
            recent_records: &records,
            norma_bin: Path::new("/bin/norma"),
        };
        let (delta, _) = build_workspace_prompt(&input, Some(&WorkspacePromptCursor::default()));
        assert!(
            delta.contains("1 个 AI") && delta.contains("终点"),
            "增量建图也要提醒单成果的默认粒度"
        );
        build_workspace_prompt(&input, None)
    };
    assert!(full.contains("既有长期背景摘要"), "首轮应带入长期记忆摘要");
    assert!(full.contains("地图1专属说明"), "聚焦地图 m1 应完整内联");
    assert!(
        !full.contains("UNFOCUSED_SECRET_NOTES"),
        "非聚焦地图 m2 不得内联全貌"
    );
    assert!(full.contains("\"loaded\":false"), "休眠项目摘要必须可见");
    assert!(full.contains("ChartMap"), "Layer 3 意图引导必须展开");

    let mut own = StaffReply::new(1, ReplyTrigger::User);
    own.push_text("SELF_REPLY_SKIP");
    own.status = norma::protocol::ReplyStatus::Done;
    records.push(SessionMessageRecord {
        seq: 2,
        at_ms: 20,
        message: TaskMessage::Staff(own),
        intent: None,
        area_id: None,
    });
    records.push(SessionMessageRecord {
        seq: 3,
        at_ms: 30,
        message: TaskMessage::User {
            text: "FOLLOW_UP_MSG".into(),
        },
        intent: None,
        area_id: None,
    });
    let maps = [map1, map2];
    let input2 = WorkspacePromptInput {
        meta: &meta,
        projects: &projects,
        wishes: &wishes,
        maps: &maps,
        focused_map_id: None,
        recent_records: &records,
        norma_bin: Path::new("/bin/norma"),
    };
    let (delta, cursor2) = build_workspace_prompt(&input2, Some(&cursor));
    assert_eq!(cursor2.last_seq, 3, "游标单调推进到 3");
    assert!(delta.contains("FOLLOW_UP_MSG"), "续轮应发送新增用户消息");
    assert!(
        !delta.contains("SELF_REPLY_SKIP"),
        "续轮不回灌 AI 自己的回复"
    );
    assert!(!delta.contains("状态变化"), "无语义状态变化不重发快照");

    let mut wake = PendingWakeQueue::default();
    wake.record_wake(ReplyTrigger::Event);
    wake.push_user_input("还在思考时补一句".into());
    assert_eq!(
        wake.take_next(false),
        Some(ReplyTrigger::User),
        "合并唤醒存在用户输入时必须升级为 User"
    );
    let returned = wake.drain_queued_inputs();
    assert_eq!(
        returned,
        vec!["还在思考时补一句".to_owned()],
        "停止生成归还排队输入"
    );
}

/// 场景：首轮用户触发 `ExpandFog` 意图并收到幕僚完成回复后，下一轮发送不带意图的自由对话并走全量 prompt 重建（`previous = None`）。
/// 预期：首轮可空展开迷雾，次轮全量 prompt 包含本轮自由对话且不重复注入 `## 本轮操作意图（ExpandFog）`。
#[test]
fn full_prompt_does_not_leak_previous_turn_intent() {
    let meta = sample_meta();
    let mut done_reply = StaffReply::new(1, ReplyTrigger::User);
    done_reply.push_text("已拨开迷雾。");
    done_reply.status = norma::protocol::ReplyStatus::Done;
    let records = vec![
        SessionMessageRecord {
            seq: 1,
            at_ms: 10,
            message: TaskMessage::User {
                text: "请拨开迷雾".into(),
            },
            intent: Some(MessageIntent::ExpandFog {
                wish_id: "w1".into(),
                map_id: "m1".into(),
                fog_node_id: "n_fog".into(),
            }),
            area_id: Some("a1".into()),
        },
        SessionMessageRecord {
            seq: 2,
            at_ms: 20,
            message: TaskMessage::Staff(done_reply),
            intent: None,
            area_id: None,
        },
        SessionMessageRecord {
            seq: 3,
            at_ms: 30,
            message: TaskMessage::User {
                text: "汇总三个项目的阻塞风险".into(),
            },
            intent: None,
            area_id: None,
        },
    ];
    let mut input = WorkspacePromptInput {
        meta: &meta,
        projects: &[],
        wishes: &[],
        maps: &[],
        focused_map_id: None,
        recent_records: &records[..1],
        norma_bin: Path::new("/bin/norma"),
    };
    let (delta, _) = build_workspace_prompt(&input, Some(&WorkspacePromptCursor::default()));
    assert!(
        delta.contains("nodes=[]"),
        "迷雾澄清后没有新成果时允许直接结案"
    );
    input.recent_records = &records;
    let (prompt, _) = build_workspace_prompt(&input, None);
    assert!(
        prompt.contains("汇总三个项目的阻塞风险"),
        "全量 prompt 必须包含最新自由对话"
    );
    assert!(
        !prompt.contains("## 本轮操作意图"),
        "上一轮已完成回复前的旧意图不得泄漏到后续自由对话"
    );
}

/// 场景：用户同意推进知识地图后，语义快照与提示词必须暴露 `execution_approved`、`default_agent`、`ApproveMap` 意图以及空闲可复用 Worker 列表。
/// 数据构造：已授权地图（`execution_approved = true, default_agent = Some("codex")`）、1 个已完成空闲 Worker（`d-idle`）与 1 个运行中 Worker（`d-busy`），外加 `MessageIntent::ApproveMap`。
/// 执行过程：调用 `build_workspace_prompt` 生成全量提示词并检查字段。
/// 预期结果：正断言含 `ApproveMap`、`execution_approved:true`、`default_agent:"codex"`、`d-idle`；负断言运行中的 `d-busy` 不出现在 `reusable_workers`。
#[test]
fn approve_map_intent_and_reusable_workers_projected_into_prompt() {
    let catalog = WorkspaceAreaCatalog::from_pairs([("a1", "demo")]);
    let (mut map, _) = create_map(
        "m-auto",
        "w-auto",
        ChartMapPayload {
            area_id: Some("a1".into()),
            destination_summary: "交付完整功能".into(),
            notes: String::new(),
            nodes: vec![
                MapNodeInput {
                    id: "ai1".into(),
                    title: "AI 编码".into(),
                    question_or_goal: "实现核心模块".into(),
                    category: MapNodeCategory::Execution,
                    actor: NodeActor::Ai,
                    area_id: Some("a1".into()),
                    blocked_by: vec![],
                },
                MapNodeInput {
                    id: "dest".into(),
                    title: "最终验收".into(),
                    question_or_goal: "人工验收".into(),
                    category: MapNodeCategory::Destination,
                    actor: NodeActor::Hitl,
                    area_id: Some("a1".into()),
                    blocked_by: vec!["ai1".into()],
                },
            ],
        },
        &catalog,
        100,
        None,
    )
    .expect("create map");
    map.execution_approved = true;
    map.default_agent = Some("codex".into());

    let mut idle = norma::protocol::Worker::new("codex", "Codex", "上一步调研", 11, "d-idle");
    idle.card_id = Some(101);
    idle.phase = norma::protocol::WorkerPhase::Finished(norma::protocol::WorkerOutcome::Succeeded);
    idle.area_id = Some("a1".into());
    let mut busy = norma::protocol::Worker::new("claude", "Claude", "并行构建", 12, "d-busy");
    busy.card_id = Some(102);
    busy.phase = norma::protocol::WorkerPhase::Running;
    busy.area_id = Some("a1".into());
    let mut unconfirmed = norma::protocol::Worker::new(
        "antigravity",
        "Antigravity CLI",
        "投递待确认",
        13,
        "d-unconf",
    );
    unconfirmed.card_id = Some(103);
    unconfirmed.phase =
        norma::protocol::WorkerPhase::Failed(norma::protocol::WorkerFailure::Unconfirmed);
    unconfirmed.area_id = Some("a1".into());

    let mut meta = sample_meta();
    meta.active_workers = vec![idle, busy, unconfirmed];
    let records = vec![SessionMessageRecord {
        seq: 1,
        at_ms: 120,
        message: TaskMessage::User {
            text: "同意按地图持续推进".into(),
        },
        intent: Some(MessageIntent::ApproveMap {
            wish_id: "w-auto".into(),
            map_id: "m-auto".into(),
            default_agent: Some("codex".into()),
            model: None,
            effort: None,
        }),
        area_id: Some("a1".into()),
    }];
    let maps = [map];
    let (prompt, _) = build_workspace_prompt(
        &WorkspacePromptInput {
            meta: &meta,
            projects: &[],
            wishes: &[],
            maps: &maps,
            focused_map_id: Some("m-auto"),
            recent_records: &records,
            norma_bin: Path::new("/bin/norma"),
        },
        None,
    );
    assert!(
        prompt.contains("ApproveMap"),
        "用户同意推进后必须注入 ApproveMap 持续执行意图"
    );
    assert!(
        prompt.contains("\"execution_approved\":true"),
        "语义状态必须暴露地图已授权持续推进"
    );
    assert!(
        prompt.contains("\"default_agent\":\"codex\""),
        "语义状态必须透传用户选择的默认智能体类型"
    );
    let state_json = prompt
        .split("## 工作空间实时状态\n")
        .nth(1)
        .and_then(|rest| rest.lines().next())
        .expect("提示词必须包含工作空间实时状态 JSON 行");
    let state: serde_json::Value = serde_json::from_str(state_json).expect("解析工作空间实时状态");
    let reusable_ids: Vec<&str> = state["reusable_workers"]
        .as_array()
        .expect("reusable_workers 应为数组")
        .iter()
        .filter_map(|item| item["dispatch_id"].as_str())
        .collect();
    assert!(
        reusable_ids.contains(&"d-idle"),
        "已完成空闲的 Worker 必须出现在 reusable_workers 供同卡复用，实际：{reusable_ids:?}"
    );
    assert!(
        !reusable_ids.contains(&"d-busy"),
        "仍在运行中的 Worker 不得出现在 reusable_workers 避免撞卡，实际：{reusable_ids:?}"
    );
    assert!(
        !reusable_ids.contains(&"d-unconf"),
        "处于 Unconfirmed 的 Worker 可能仍在运行或待处理，不得出现在 reusable_workers，实际：{reusable_ids:?}"
    );
}

/// 场景：验证已软删除愿望关联推进图的待采用提议不会泄露到幕僚语义状态 JSON，未删愿望提议仍保留。
/// 数据构造：1 条 `Archived` 愿望（绑定 `m-del`）和 1 条 `Open` 愿望（绑定 `m-live`），各挂 1 条 `StaffProposal`。
/// 执行过程：调用 `build_workspace_prompt` 并解析 `## 工作空间实时状态` JSON 中的 `active_proposals`。
/// 预期结果：仅包含 `m-live` 对应提议（id=2），已删愿望提议（id=1）被过滤。
#[test]
fn workspace_prompt_hides_proposals_for_archived_wish_maps() {
    let mut meta = sample_meta();
    let mk_prop = |id: u64, map_id: &str| -> norma::protocol::StaffProposal {
        serde_json::from_value(serde_json::json!({
            "id": id, "agent": "claude", "title": format!("提议 {id}"), "prompt": "go",
            "why": "why", "approved": false, "map_ref": { "map_id": map_id, "node_id": "n1" }
        }))
        .expect("构造提议")
    };
    let mk_wish = |id: &str, status: &str, map_id: &str| -> Wish {
        serde_json::from_value(serde_json::json!({
            "id": id, "title": id, "owner": "agent", "status": status,
            "map_id": map_id, "created_at_ms": 1, "updated_at_ms": 2
        }))
        .expect("构造愿望")
    };
    meta.active_proposals = vec![mk_prop(1, "m-del"), mk_prop(2, "m-live")];
    let wishes = vec![
        mk_wish("w-del", "archived", "m-del"),
        mk_wish("w-live", "open", "m-live"),
    ];
    let (prompt, _) = build_workspace_prompt(
        &WorkspacePromptInput {
            meta: &meta,
            projects: &[],
            wishes: &wishes,
            maps: &[],
            focused_map_id: None,
            recent_records: &[],
            norma_bin: Path::new("/bin/norma"),
        },
        None,
    );
    let state_json = prompt
        .split("## 工作空间实时状态\n")
        .nth(1)
        .and_then(|rest| rest.lines().next())
        .expect("提示词必须包含工作空间实时状态 JSON 行");
    let state: serde_json::Value = serde_json::from_str(state_json).expect("解析工作空间实时状态");
    let ids: Vec<u64> = state["active_proposals"]
        .as_array()
        .expect("active_proposals 应为数组")
        .iter()
        .filter_map(|p| p["id"].as_u64())
        .collect();
    assert_eq!(
        ids,
        vec![2],
        "已删除愿望推进图上的旧提议必须从幕僚状态中隐藏"
    );
}
