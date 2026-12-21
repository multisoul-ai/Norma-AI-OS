//! MapWorker 续跑状态机专项回归：复现 InfCode「仍有 AI 步骤却暂停」、无进展有界停滞、用户暂停与人工关卡不自动恢复。

use brain::knowledge_map::{
    create_map, set_node_status_as_worker, user_complete_node, NodeStatusUpdate,
    WorkspaceAreaCatalog,
};
use brain::lane::map_worker_continuation::{
    actionable_ai_node_ids, ContinuationTracker, MapProgressSnapshot, TurnOutcomeKind,
    TurnSettlement, ERROR_REMOTE_CANCELLED, MAX_NO_PROGRESS_CONTINUES, PAUSE_REASON_HITL,
    PAUSE_REASON_NODE_FAILED, PAUSE_REASON_REVIEW, PAUSE_REASON_STALLED_NO_PROGRESS,
    PAUSE_REASON_UNAPPROVED, PAUSE_REASON_USER,
};
use norma::protocol::{
    ChartMapPayload, KnowledgeMap, MapNodeCategory, MapNodeInput, NodeActor, NodeStatus,
};

fn build_map(nodes: Vec<MapNodeInput>, approved: bool) -> KnowledgeMap {
    let catalog = WorkspaceAreaCatalog::from_pairs([("a1", "Alpha")]);
    let (mut map, _) = create_map(
        "map-cont",
        "wish-cont",
        ChartMapPayload {
            destination_summary: "完成 InfCode 企业 IP 白名单".into(),
            notes: String::new(),
            area_id: Some("a1".into()),
            nodes,
        },
        &catalog,
        100,
        None,
    )
    .expect("建图成功");
    map.execution_approved = approved;
    map
}

fn node(
    id: &str,
    title: &str,
    cat: MapNodeCategory,
    actor: NodeActor,
    deps: &[&str],
) -> MapNodeInput {
    MapNodeInput {
        id: id.into(),
        title: title.into(),
        question_or_goal: format!("执行 {title}"),
        category: cat,
        actor,
        area_id: Some("a1".into()),
        blocked_by: deps.iter().map(|d| (*d).into()).collect(),
    }
}

/// 场景：复现 InfCode 场景——「核对登录和业务请求入口」仍为可执行 AI 节点时，Worker 提到外部目录受限并提前结束回合。
/// 数据构造：已批准推进图含 `check_entry`（Ready AI）、`impl`（Pending AI）与 `accept`（HITL 终点）。
/// 执行过程：第 1 回合无进展结束触发续推；第 2 回合将 `check_entry` 标为 Running 但仍未结案；第 3 回合完成 `check_entry` 解锁 `impl`。
/// 预期结果：正断言提前结束与 Running 未结案均返回 `AutoContinue` 且提示词含节点名，完成前置后无进展计数清零并继续推进 `impl`。
#[test]
fn continuation_resumes_actionable_ai_and_resets_after_real_progress() {
    let mut map = build_map(
        vec![
            node(
                "check_entry",
                "核对登录和业务请求入口",
                MapNodeCategory::Research,
                NodeActor::Ai,
                &[],
            ),
            node(
                "impl",
                "补充白名单校验",
                MapNodeCategory::Execution,
                NodeActor::Ai,
                &["check_entry"],
            ),
            node(
                "accept",
                "人工验收",
                MapNodeCategory::Destination,
                NodeActor::Hitl,
                &["impl"],
            ),
        ],
        true,
    );
    let mut tracker = ContinuationTracker::default();
    let before1 = MapProgressSnapshot::from_map(&map);
    // 同一张图明确拒绝越界请求时，不能把原指令重投，也不应消耗后续显式恢复的重试额度。
    let denied = tracker.decide_after_turn(&before1, &map, TurnOutcomeKind::RequestDeclined, "");
    let reason_code = "staff.map_worker.request_declined";
    assert_eq!(
        denied,
        TurnSettlement::Failed { reason_code },
        "拒绝时应停止"
    );
    let fresh = ContinuationTracker::default();
    assert_eq!(tracker, fresh, "未启动续跑不计入重试");
    let s1 = tracker.decide_after_turn(
        &before1,
        &map,
        TurnOutcomeKind::Completed,
        "外部目录受限，回到主仓库。",
    );
    match s1 {
        TurnSettlement::AutoContinue {
            prompt,
            actionable_node_ids,
            attempt,
            no_progress_attempts,
        } => {
            assert_eq!(
                actionable_node_ids,
                vec!["check_entry"],
                "应继续聚焦未完成 AI 节点"
            );
            assert!(
                prompt.contains("核对登录和业务请求入口"),
                "续跑提示词应列出节点标题"
            );
            assert_eq!(
                (attempt, no_progress_attempts),
                (1, 1),
                "无进展首次续推计数应为 1"
            );
        }
        other => panic!("仍有可执行 AI 节点时不得提前暂停，实际：{other:?}"),
    }

    let before2 = MapProgressSnapshot::from_map(&map);
    let rev = map.revision;
    set_node_status_as_worker(
        &mut map,
        NodeStatusUpdate {
            expected_revision: rev,
            node_id: "check_entry".into(),
            status: NodeStatus::Running,
            summary: None,
            artifact_refs: vec![],
            reason: None,
            now_ms: 101,
            anchor_seq: None,
        },
    )
    .expect("mark running");
    let s2 = tracker.decide_after_turn(&before2, &map, TurnOutcomeKind::Completed, "仍在排查");
    assert!(
        matches!(
            s2,
            TurnSettlement::AutoContinue {
                attempt: 2,
                no_progress_attempts: 2,
                ..
            }
        ),
        "仅 Ready -> Running 不计为实质进展，应在第 2 次预算内续推"
    );

    let before3 = MapProgressSnapshot::from_map(&map);
    let rev = map.revision;
    set_node_status_as_worker(
        &mut map,
        NodeStatusUpdate {
            expected_revision: rev,
            node_id: "check_entry".into(),
            status: NodeStatus::Done,
            summary: Some("已确认入口".into()),
            artifact_refs: vec![],
            reason: None,
            now_ms: 102,
            anchor_seq: None,
        },
    )
    .expect("mark done");
    let s3 = tracker.decide_after_turn(&before3, &map, TurnOutcomeKind::Completed, "入口已完成");
    match s3 {
        TurnSettlement::AutoContinue {
            actionable_node_ids,
            attempt,
            no_progress_attempts,
            ..
        } => {
            assert_eq!(
                actionable_node_ids,
                vec!["impl"],
                "完成前置后应自动续推下游 AI 节点"
            );
            assert_eq!(attempt, 3, "总续推次数应累计");
            assert_eq!(
                no_progress_attempts, 0,
                "有实质进展后连续无进展计数必须清零"
            );
        }
        other => panic!("完成前置并解锁下游 AI 节点后应继续推进，实际：{other:?}"),
    }
}

/// 场景：验证连续无进展回合、长任务与远端意外取消均严格有界并给出清晰原因。
/// 数据构造：含 `check_entry`（Ready AI）与 `accept`（HITL 终点）的已批准推进图。
/// 执行过程：分别模拟连续无进展、已续跑 12 轮但尚未空转及连续 `RemoteCancelled`。
/// 预期结果：无进展超 `MAX_NO_PROGRESS_CONTINUES` 暂停并含节点名与最后说明；长任务仍续跑；远端取消不会误标为用户暂停，超限后收口为 `Failed(ERROR_REMOTE_CANCELLED)`。
#[test]
fn continuation_bounds_no_progress_long_task_and_remote_cancel() {
    let map = build_map(
        vec![
            node(
                "check_entry",
                "核对登录和业务请求入口",
                MapNodeCategory::Research,
                NodeActor::Ai,
                &[],
            ),
            node(
                "accept",
                "人工验收",
                MapNodeCategory::Destination,
                NodeActor::Hitl,
                &["check_entry"],
            ),
        ],
        true,
    );
    let snap = MapProgressSnapshot::from_map(&map);
    let mut tracker = ContinuationTracker::default();
    for expected in 1..=MAX_NO_PROGRESS_CONTINUES {
        let s = tracker.decide_after_turn(&snap, &map, TurnOutcomeKind::Completed, "外部目录受限");
        assert!(
            matches!(s, TurnSettlement::AutoContinue { no_progress_attempts, .. } if no_progress_attempts == expected),
            "第 {expected} 次无进展应仍在预算内续推"
        );
    }
    match tracker.decide_after_turn(
        &snap,
        &map,
        TurnOutcomeKind::Completed,
        "外部目录受限，回到主仓库",
    ) {
        TurnSettlement::Paused {
            reason_code,
            detail,
        } => {
            assert_eq!(
                reason_code, PAUSE_REASON_STALLED_NO_PROGRESS,
                "超限后应返回无进展停滞原因"
            );
            let detail = detail.expect("必须附带停滞详情");
            assert!(
                detail.contains("核对登录和业务请求入口") && detail.contains("外部目录受限"),
                "停滞原因必须包含未完成节点标题与最后说明：{detail}"
            );
        }
        other => panic!("超限无进展必须暂停，实际：{other:?}"),
    }

    let mut long_task = ContinuationTracker {
        no_progress_continues: 0,
        total_continues: 12,
    };
    assert!(
        matches!(
            long_task.decide_after_turn(&snap, &map, TurnOutcomeKind::Completed, ""),
            TurnSettlement::AutoContinue { attempt: 13, .. }
        ),
        "前十二轮有进展，第十三轮不能强制审批"
    );
    let mut rc_tracker = ContinuationTracker::default();
    for _ in 0..MAX_NO_PROGRESS_CONTINUES {
        let s = rc_tracker.decide_after_turn(&snap, &map, TurnOutcomeKind::RemoteCancelled, "");
        assert!(
            matches!(s, TurnSettlement::AutoContinue { .. }),
            "远端意外取消不得误标为用户暂停，在预算内应尝试续推"
        );
    }
    assert_eq!(
        rc_tracker.decide_after_turn(&snap, &map, TurnOutcomeKind::RemoteCancelled, ""),
        TurnSettlement::Failed {
            reason_code: ERROR_REMOTE_CANCELLED
        },
        "远端持续取消超限后应收口为 Failed(ERROR_REMOTE_CANCELLED)"
    );
}

/// 场景：验证用户手动暂停、人工关卡（HITL/Me/Destination）、未批准图、失败节点与前置已满足的 AI 迷雾节点各自遵守边界。
/// 数据构造：分别构造含可执行 AI、人工关卡、个人事项、AI 迷雾、失败 AI 及已完成终点的推进图。
/// 执行过程：调用 `actionable_ai_node_ids` 与 `decide_after_turn`。
/// 预期结果：用户暂停和人工关卡/未批准/失败节点绝不返回 `AutoContinue`；前置已满足的 AI 迷雾返回可推进；终点完成返回 `Completed`。
#[test]
fn continuation_never_resumes_user_pause_human_gates_or_failed_nodes() {
    let ai_map = build_map(
        vec![
            node(
                "a",
                "核对入口",
                MapNodeCategory::Research,
                NodeActor::Ai,
                &[],
            ),
            node(
                "accept",
                "人工验收",
                MapNodeCategory::Destination,
                NodeActor::Hitl,
                &["a"],
            ),
        ],
        true,
    );
    let mut tracker = ContinuationTracker::default();
    let snap = MapProgressSnapshot::from_map(&ai_map);
    assert_eq!(
        tracker.decide_after_turn(&snap, &ai_map, TurnOutcomeKind::UserCancelled, ""),
        TurnSettlement::Paused {
            reason_code: PAUSE_REASON_USER,
            detail: None
        },
        "用户手动暂停即使仍有就绪 AI 节点也绝不自动恢复"
    );

    let mut unapproved = ai_map.clone();
    unapproved.execution_approved = false;
    assert_eq!(
        tracker.decide_after_turn(
            &MapProgressSnapshot::from_map(&unapproved),
            &unapproved,
            TurnOutcomeKind::Completed,
            ""
        ),
        TurnSettlement::Paused {
            reason_code: PAUSE_REASON_UNAPPROVED,
            detail: None
        },
        "未批准自动推进的地图绝不自动续推"
    );

    let mut hitl_map = build_map(
        vec![
            node(
                "gate",
                "拍板方案",
                MapNodeCategory::Grilling,
                NodeActor::Hitl,
                &[],
            ),
            node(
                "me_step",
                "配置密钥",
                MapNodeCategory::Execution,
                NodeActor::Me,
                &[],
            ),
            node(
                "accept",
                "验收",
                MapNodeCategory::Destination,
                NodeActor::Hitl,
                &["gate", "me_step"],
            ),
        ],
        true,
    );
    assert!(
        actionable_ai_node_ids(&hitl_map).is_empty(),
        "人工节点不得被当作可执行 AI 节点"
    );
    assert_eq!(
        tracker.decide_after_turn(
            &MapProgressSnapshot::from_map(&hitl_map),
            &hitl_map,
            TurnOutcomeKind::Completed,
            ""
        ),
        TurnSettlement::Paused {
            reason_code: PAUSE_REASON_HITL,
            detail: None
        },
        "到达人工关卡必须停在 PAUSE_REASON_HITL"
    );

    user_complete_node(&mut hitl_map, "gate", Some("已拍板".into()), 110).expect("complete gate");
    user_complete_node(&mut hitl_map, "me_step", Some("已配置".into()), 111).expect("complete me");
    user_complete_node(&mut hitl_map, "accept", Some("已验收".into()), 112).expect("complete dest");
    assert_eq!(
        tracker.decide_after_turn(
            &MapProgressSnapshot::from_map(&hitl_map),
            &hitl_map,
            TurnOutcomeKind::Completed,
            ""
        ),
        TurnSettlement::Completed,
        "终点完成后必须返回 Completed"
    );

    let mut failed_map = ai_map.clone();
    let rev = failed_map.revision;
    set_node_status_as_worker(
        &mut failed_map,
        NodeStatusUpdate {
            expected_revision: rev,
            node_id: "a".into(),
            status: NodeStatus::Failed,
            summary: None,
            artifact_refs: vec![],
            reason: Some("外部硬阻塞".into()),
            now_ms: 120,
            anchor_seq: None,
        },
    )
    .expect("mark failed");
    assert!(
        actionable_ai_node_ids(&failed_map).is_empty(),
        "失败 AI 节点不得无限自动重试"
    );
    assert!(
        matches!(
            tracker.decide_after_turn(
                &MapProgressSnapshot::from_map(&failed_map),
                &failed_map,
                TurnOutcomeKind::Completed,
                ""
            ),
            TurnSettlement::Paused {
                reason_code: PAUSE_REASON_NODE_FAILED,
                ..
            }
        ),
        "显式标为 Failed 的 AI 节点应暂停等待用户处理"
    );

    let fog_map = build_map(
        vec![
            node(
                "fog",
                "待调研未知区域",
                MapNodeCategory::Fog,
                NodeActor::Ai,
                &[],
            ),
            node(
                "accept",
                "验收",
                MapNodeCategory::Destination,
                NodeActor::Hitl,
                &["fog"],
            ),
        ],
        true,
    );
    assert_eq!(
        actionable_ai_node_ids(&fog_map),
        vec!["fog"],
        "前置已满足的 AI 迷雾节点应纳入可续推集合"
    );
}

/// AI 实现完成后只剩终点，返回一次待验收。加入独立就绪节点则先做该项，挂起的提问不能重放。
#[test]
fn review_is_only_due_when_all_required_work_is_resolved() {
    let mut map = build_map(
        vec![
            node("a", "实现", MapNodeCategory::Execution, NodeActor::Ai, &[]),
            node("b", "验证", MapNodeCategory::Execution, NodeActor::Ai, &[]),
            node(
                "end",
                "验收",
                MapNodeCategory::Destination,
                NodeActor::Hitl,
                &["a", "b"],
            ),
        ],
        true,
    );
    let mut tracker = ContinuationTracker::default();
    let before = MapProgressSnapshot::from_map(&map);
    map.nodes[0].pending_question_id = Some("q1".into());
    assert_eq!(actionable_ai_node_ids(&map), vec!["b"], "只推进独立分支");
    map.nodes[1].status = NodeStatus::Done;
    assert!(
        !matches!(
            tracker.decide_after_turn(&before, &map, TurnOutcomeKind::Completed, ""),
            TurnSettlement::Paused {
                reason_code: PAUSE_REASON_REVIEW,
                ..
            }
        ),
        "提问未答不能验收"
    );
    map.nodes[0].pending_question_id = None;
    map.nodes[0].status = NodeStatus::Done;
    map.nodes[2].status = NodeStatus::Ready;
    assert!(
        matches!(
            tracker.decide_after_turn(&before, &map, TurnOutcomeKind::Completed, "已验证"),
            TurnSettlement::Paused {
                reason_code: PAUSE_REASON_REVIEW,
                ..
            }
        ),
        "两项都完成，等待用户验收"
    );
}
