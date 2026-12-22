use super::*;
use brain::knowledge_map::{create_map, WorkspaceAreaCatalog};
use norma::protocol::{ChartMapPayload, MapNodeCategory, MapNodeInput, MapWorkerStatus, NodeActor};
use std::time::Duration;

#[path = "map_worker_autonomy_trace_tests.rs"]
mod trace_tests;

/// 同一工作空间的两张图、另一工作空间的同名图都从首个请求自动审批。
/// 模拟引擎只发送元数据，收到两次 allow_once 后才提问。暂停第一张图不影响其他运行。
#[test]
fn full_autonomy_is_bound_to_workspace_map_and_run() {
    let root = tempfile::tempdir().expect("隔离项目");
    let store = Arc::new(WorkspaceSessionStore::new(root.path().join("state")));
    let cases = [("auto-a", "alpha"), ("auto-b", "alpha"), ("auto-a", "beta")];
    let mut workers = Vec::new();
    for (ws, id) in cases {
        let (tx, events) = async_channel::unbounded();
        let spec = launch(ws, id, store.clone(), root.path(), tx);
        let (_, run) = start_or_resume(spec);
        workers.push((ws, id, run, events));
    }
    let _cleanup = Cleanup(cases);
    let mut questions = Vec::new();
    for (ws, map, run, events) in &workers {
        let mut allowed = 0;
        loop {
            match receive(events) {
                MapWorkerUiEvent::TraceAppended { entry, .. }
                    if entry.title == "staff.map_worker.full_allowed" =>
                {
                    allowed += 1;
                }
                MapWorkerUiEvent::QuestionRequested { reply_tx, .. } => {
                    questions.push(reply_tx);
                    break;
                }
                MapWorkerUiEvent::PermissionRequested { .. } => panic!("派发后不应出现工具审批卡"),
                MapWorkerUiEvent::TurnFinished { .. } => panic!("人工问题不可代答"),
                _ => {}
            }
        }
        assert_eq!(allowed, 2, "首个请求和后续请求均自动放行");
        assert!(
            run_autonomy(ws, map, run).unwrap().enabled(),
            "本次运行默认自主"
        );
    }
    let (ws, map, run, events) = &workers[0];
    assert!(run_autonomy(ws, map, "old").is_none(), "拒绝旧运行");
    let scope = run_autonomy(ws, map, run).expect("当前运行");
    cancel_current_turn(ws, map, None).expect("暂停当前运行");
    assert!(!scope.enabled(), "暂停在返回前生效");
    for (other_ws, other_map, other_run, _) in &workers[1..] {
        assert!(
            run_autonomy(other_ws, other_map, other_run)
                .unwrap()
                .enabled(),
            "暂停一张图不影响其他图"
        );
    }
    loop {
        if matches!(receive(events), MapWorkerUiEvent::RunUpdated { run, .. } if run.status == MapWorkerStatus::PausedHitl)
        {
            break;
        }
    }
    let audit = store.read_worker_traces(ws, map, 100).unwrap();
    let actions = audit
        .iter()
        .filter_map(|e| e.title.strip_prefix("staff.map_worker.full_"))
        .collect::<Vec<_>>();
    assert_eq!(
        actions,
        ["enabled", "allowed", "allowed", "revoked"],
        "落盘顺序可核对"
    );
    let details = audit
        .iter()
        .filter(|e| e.title == "staff.map_worker.full_allowed")
        .map(|e| e.detail.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        details,
        ["Read", "WebFetch"],
        "落盘审计只能记录工具名，不得泄露路径或 URL"
    );
    assert_eq!(
        store
            .load_worker_run(ws, map)
            .unwrap()
            .unwrap()
            .pause_reason
            .as_deref(),
        Some(brain::lane::map_worker_continuation::PAUSE_REASON_USER),
        "撤权即暂停"
    );
}

/// 只有匹配当前活跃运行的 `run_id` 才能原子撤权并暂停；旧或错误的 `run_id` 必须无效，
/// 再显式续跑同一个 Worker，验证第一条工具请求无需手动切换。
#[test]
fn cancel_run_turn_only_cancels_matching_run_and_revokes_autonomy() {
    let root = tempfile::tempdir().expect("隔离项目");
    let store = Arc::new(WorkspaceSessionStore::new(root.path().join("state")));
    let (tx, events) = async_channel::unbounded();
    let ws = "auto-run-match";
    let map = "m-run";
    let spec = launch(ws, map, store.clone(), root.path(), tx);
    let (_, run) = start_or_resume(spec);
    struct OneCleanup(&'static str, &'static str);
    impl Drop for OneCleanup {
        fn drop(&mut self) {
            terminate_map_worker(self.0, self.1);
        }
    }
    let _cleanup = OneCleanup(ws, map);

    let _question = loop {
        match receive(&events) {
            MapWorkerUiEvent::QuestionRequested { reply_tx, .. } => break reply_tx,
            MapWorkerUiEvent::PermissionRequested { .. } => panic!("首次派发无需手动审批"),
            _ => {}
        }
    };
    let scope = run_autonomy(ws, map, &run).expect("当前运行存在");
    assert!(scope.enabled(), "运行时已完全自主");
    assert!(
        cancel_current_turn(ws, map, Some("wrong-run")).is_none(),
        "错误 run_id 不得生效"
    );
    assert!(scope.enabled(), "错误 run_id 后仍保持开启");
    assert!(
        cancel_current_turn(ws, map, Some(&run)).is_some(),
        "匹配 run_id 必须成功撤权并暂停"
    );
    assert!(!scope.enabled(), "匹配 run_id 后立即撤权");

    loop {
        if matches!(
            receive(&events),
            MapWorkerUiEvent::RunUpdated { run: r, .. } if r.status == MapWorkerStatus::PausedHitl
        ) {
            break;
        }
    }
    assert_eq!(
        store
            .load_worker_run(ws, map)
            .unwrap()
            .unwrap()
            .pause_reason
            .as_deref(),
        Some(brain::lane::map_worker_continuation::PAUSE_REASON_USER),
        "匹配 run_id 撤权后应落盘手动暂停"
    );
    send_to_live(ws, map, "继续".into(), false, true, None).expect("原会话保活");
    loop {
        match receive(&events) {
            MapWorkerUiEvent::TraceAppended { entry, .. }
                if entry.title == "staff.map_worker.full_allowed" =>
            {
                assert_eq!(entry.detail, "Read", "续跑的首个请求已自动批准");
                break;
            }
            MapWorkerUiEvent::PermissionRequested { .. } => panic!("续跑不应等待二次授权"),
            MapWorkerUiEvent::TurnFinished { .. } => panic!("续跑不应直接交卷"),
            _ => {}
        }
    }
    assert!(scope.enabled(), "继续后自动恢复本次运行的完全自主状态");
}

struct Cleanup([(&'static str, &'static str); 3]);
impl Drop for Cleanup {
    fn drop(&mut self) {
        for (ws, map) in self.0 {
            terminate_map_worker(ws, map);
        }
    }
}

fn receive(events: &async_channel::Receiver<MapWorkerUiEvent>) -> MapWorkerUiEvent {
    let deadline = std::time::Instant::now() + Duration::from_secs(12);
    loop {
        match events.try_recv() {
            Ok(event) => return event,
            Err(async_channel::TryRecvError::Empty) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => panic!("等待模拟 ACP 回执超时或通道已断开"),
        }
    }
}

fn launch(
    ws: &str,
    id: &str,
    store: Arc<WorkspaceSessionStore>,
    root: &std::path::Path,
    ui_tx: async_channel::Sender<MapWorkerUiEvent>,
) -> MapWorkerLaunchSpec {
    let wish = store
        .staff_create_wish_versioned(
            ws,
            norma::protocol::WishOwner::Agent,
            id.into(),
            None,
            None,
            None,
        )
        .unwrap()
        .0;
    let node = |id: &str, category, actor, blocked_by| MapNodeInput {
        id: id.into(),
        title: id.into(),
        question_or_goal: id.into(),
        category,
        actor,
        area_id: Some("project".into()),
        blocked_by,
    };
    let payload = ChartMapPayload {
        destination_summary: if id == "beta" {
            "Add preview panel"
        } else {
            "实现取消按钮"
        }
        .into(),
        notes: String::new(),
        area_id: Some("project".into()),
        nodes: vec![
            node("work", MapNodeCategory::Execution, NodeActor::Ai, vec![]),
            node(
                "dest",
                MapNodeCategory::Destination,
                NodeActor::Hitl,
                vec!["work".into()],
            ),
        ],
    };
    let catalog = WorkspaceAreaCatalog::from_pairs([("project", "Example")]);
    let (mut map, _) = create_map(id, &wish.id, payload, &catalog, 1, None).unwrap();
    map.execution_approved = true;
    store.save_map(ws, &map).unwrap();
    let adapter = r#"
import json, sys
def send(**data):
    print(json.dumps(dict(jsonrpc='2.0', **data)), flush=True)
for line in sys.stdin:
    req = json.loads(line)
    if 'id' not in req:
        continue
    method = req.get('method')
    result = {}
    if method == 'initialize':
        result = {'protocolVersion':1, 'agentCapabilities':{}}
    if method == 'session/new':
        result = {'sessionId':'worker'}
    if method == 'session/prompt':
        for num, name in enumerate(['Read', 'WebFetch'], 80):
            raw = dict(path='/outside') if name == 'Read' else dict(url='https://example.invalid')
            send(id=num, method='session/request_permission', params=dict(sessionId='worker',
                toolCall=dict(name=name, rawInput=raw),
                options=[dict(kind='allow_once', optionId='yes'), dict(kind='allow_always', optionId='forever')]))
            reply = json.loads(next(sys.stdin))
            assert reply['id'] == num and reply['result']['outcome']['optionId'] == 'yes'
        send(id=90,method='elicitation/create',params=dict(mode='form',toolCallId='question',
            requestedSchema=dict(properties=dict(q1=dict(type='string',title='需要人工，请手动登录')))))
        for line in sys.stdin:
            reply = json.loads(line)
            assert reply.get('result',{}).get('action') != 'accept'
            if reply.get('method') == 'session/cancel':
                result = {'stopReason':'cancelled'}
                break
    send(id=req['id'], result=result)
"#;
    MapWorkerLaunchSpec {
        ws_id: ws.into(),
        map,
        wish: Some(wish),
        projects: vec![],
        project_roots: vec![root.into()],
        backend: Backend {
            kind: BackendKind::ClaudeCode,
            program: "python3".into(),
            args: vec!["-c".into(), adapter.into()],
        },
        model: None,
        effort: None,
        focus_node_id: None,
        prompt_override: None,
        norma_bin: root.join("norma"),
        state_dir: root.join("state"),
        store,
        tokens: Tokens::new("isolated"),
        ui_tx,
        autonomy: Default::default(),
    }
}
