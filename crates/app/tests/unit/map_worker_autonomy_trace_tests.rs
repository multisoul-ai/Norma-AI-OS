use super::*;

/// 暂停后只允许接收宿主发出的完全自主开启/撤权系统轨迹或宿主暂停快照；
/// 模型同键名消息与迟到的权限/提问/交卷事件必须全部拦截，防止暂停态复活。
#[test]
fn allow_paused_worker_event_only_passes_host_autonomy_system_traces() {
    use crate::app::MultisoulApp;
    use norma::protocol::{
        ChartMapPayload, MapNodeCategory, MapNodeInput, MapWorkerRun, MapWorkerTraceEntry,
        MapWorkerTraceKind, NodeActor,
    };

    let system_trace = |title: &str, kind: MapWorkerTraceKind| MapWorkerUiEvent::TraceAppended {
        ws_id: "ws".into(),
        map_id: "m".into(),
        entry: MapWorkerTraceEntry {
            seq: 1,
            at_ms: 1,
            kind,
            title: title.into(),
            detail: String::new(),
            status: None,
        },
    };
    assert!(
        MultisoulApp::allow_paused_worker_event(&system_trace(
            "staff.map_worker.full_enabled",
            MapWorkerTraceKind::System
        )),
        "宿主授权轨迹应送达"
    );
    assert!(
        MultisoulApp::allow_paused_worker_event(&system_trace(
            "staff.map_worker.full_revoked",
            MapWorkerTraceKind::System
        )),
        "暂停后宿主撤权轨迹必须送达"
    );
    assert!(
        !MultisoulApp::allow_paused_worker_event(&system_trace(
            "staff.map_worker.full_revoked",
            MapWorkerTraceKind::Message
        )),
        "模型消息伪装同键名必须拦截"
    );
    assert!(
        MultisoulApp::allow_paused_worker_event(&system_trace(
            "staff.map_worker.full_allowed",
            MapWorkerTraceKind::Permission
        )),
        "暂停前已落盘的自动批准轨迹必须送达实时流"
    );
    assert!(
        !MultisoulApp::allow_paused_worker_event(&system_trace(
            "staff.map_worker.full_allowed",
            MapWorkerTraceKind::Message
        )),
        "模型消息伪装 full_allowed 必须拦截"
    );
    assert!(
        !MultisoulApp::allow_paused_worker_event(&system_trace(
            "turn_end",
            MapWorkerTraceKind::TurnEnd
        )),
        "暂停后 TurnEnd 不得放行"
    );

    let (perm_tx, _) = std::sync::mpsc::channel();
    assert!(
        !MultisoulApp::allow_paused_worker_event(&MapWorkerUiEvent::PermissionRequested {
            ws_id: "ws".into(),
            request: brain::acp::worker_hosts::WorkerPermissionRequest {
                request_id: "p1".into(),
                map_id: "m".into(),
                tool: "Bash".into(),
                summary: String::new(),
                reason: String::new(),
            },
            reply_tx: perm_tx,
        }),
        "暂停后迟到的权限卡必须拦截"
    );
    let (q_tx, _) = std::sync::mpsc::channel();
    assert!(
        !MultisoulApp::allow_paused_worker_event(&MapWorkerUiEvent::QuestionRequested {
            ws_id: "ws".into(),
            request: brain::acp::worker_hosts::WorkerQuestionRequest {
                question_id: "q1".into(),
                map_id: "m".into(),
                items: vec![],
            },
            reply_tx: q_tx,
        }),
        "暂停后迟到的提问卡必须拦截"
    );
    let dummy_run = MapWorkerRun {
        activity: None,
        attempt_id: None,
        run_id: "r1".into(),
        map_id: "m".into(),
        status: MapWorkerStatus::Running,
        backend: "codex".into(),
        model: None,
        effort: None,
        active_focus_node_id: None,
        started_at_ms: 1,
        last_activity_ms: 1,
        last_summary: None,
        last_error: None,
        pause_reason: None,
        no_progress_continues: 0,
        queued_messages: 0,
    };
    assert!(
        !MultisoulApp::allow_paused_worker_event(&MapWorkerUiEvent::RunUpdated {
            ws_id: "ws".into(),
            run: dummy_run.clone(),
        }),
        "暂停后运行状态更新不得覆盖"
    );
    assert!(
        !MultisoulApp::allow_paused_worker_event(&MapWorkerUiEvent::TurnFinished {
            ws_id: "ws".into(),
            map_id: "m".into(),
            run: dummy_run,
            summary: String::new(),
            error: None,
            leftover_running_nodes: vec![],
        }),
        "暂停后迟到的交卷事件必须拦截"
    );

    let catalog = WorkspaceAreaCatalog::from_pairs([("project", "Example")]);
    let (mut map, _) = create_map(
        "m",
        "w",
        ChartMapPayload {
            destination_summary: "g".into(),
            notes: String::new(),
            area_id: Some("project".into()),
            nodes: vec![MapNodeInput {
                id: "dest".into(),
                title: "dest".into(),
                question_or_goal: "dest".into(),
                category: MapNodeCategory::Destination,
                actor: NodeActor::Hitl,
                area_id: Some("project".into()),
                blocked_by: vec![],
            }],
        },
        &catalog,
        1,
        None,
    )
    .unwrap();
    assert!(
        !MultisoulApp::allow_paused_worker_event(&MapWorkerUiEvent::Snapshot {
            ws_id: "ws".into(),
            map: Box::new(map.clone()),
        }),
        "无托管暂停快照不得放行"
    );
    map.host_schedule = Some(norma::protocol::HostSchedule {
        version: 1,
        checks: vec![],
        control: norma::protocol::HostControl::Paused,
        attempt: None,
        stalled: 0,
        receipts: Default::default(),
        pending_notice: None,
    });
    assert!(
        MultisoulApp::allow_paused_worker_event(&MapWorkerUiEvent::Snapshot {
            ws_id: "ws".into(),
            map: Box::new(map),
        }),
        "托管暂停快照应保留放行"
    );
}

/// 并发撤权抢在 `full_allowed` 写迹之前发生时，审计顺序必须先 `full_enabled`、再 `full_allowed`、
/// 最后 `full_revoked`，绝不能把撤权写在自动批准之前；并发开启也不得抢在 `permission_pending` 之前。
#[test]
fn record_acp_trace_preserves_order_with_concurrent_enable_and_revoke() {
    use crate::app::brain_host::map_worker_loop::record_acp_trace;
    use brain::acp::trace::{TraceItem, TraceKind};

    let root = tempfile::tempdir().expect("隔离项目");
    let store = Arc::new(WorkspaceSessionStore::new(root.path().join("state")));
    let (tx, _rx) = async_channel::unbounded();
    let spec = launch("ws-order", "m-order", store.clone(), root.path(), tx);
    let seq = std::cell::Cell::new(0);

    spec.autonomy.set_active(true);
    assert!(spec.autonomy.enable(), "开启完全自主");
    spec.autonomy.set_active(false);
    record_acp_trace(
        &spec,
        &seq,
        &TraceItem::new(
            TraceKind::Permission,
            "staff.map_worker.full_allowed",
            "Bash",
        ),
    );

    spec.autonomy.set_active(true);
    assert!(spec.autonomy.enable(), "再次开启前已有挂起请求");
    record_acp_trace(
        &spec,
        &seq,
        &TraceItem::new(
            TraceKind::Permission,
            "staff.map_worker.permission_pending",
            "Read",
        ),
    );

    let titles = store
        .read_worker_traces("ws-order", "m-order", 20)
        .unwrap()
        .into_iter()
        .map(|entry| entry.title)
        .collect::<Vec<_>>();
    assert_eq!(
        titles,
        [
            "staff.map_worker.full_enabled",
            "staff.map_worker.full_allowed",
            "staff.map_worker.full_revoked",
            "staff.map_worker.permission_pending",
            "staff.map_worker.full_enabled",
        ],
        "授权与撤权审计必须严格遵循实际动作先后顺序"
    );
}
