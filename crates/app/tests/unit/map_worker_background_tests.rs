use super::*;
use brain::acp::worker_hosts::{WorkerPermissionRequest, WorkerQuestionRequest};
use gpui::TestAppContext;
use std::sync::mpsc::{self, TryRecvError};

/// A 在后台请求权限，切回后又提出问题。往返总览与 B，再在 A 作答。
/// 两次切换都不能替人拒绝或向 B 显示卡片，两条回复只能发给各自原有的接收端。
#[test]
fn worker_requests_survive_workspace_switch() {
    let dir = tempfile::tempdir().expect("isolated app directory");
    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| {
        MultisoulApp::new_with_pty_factory_and_database_paths(
            cx,
            Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
            storage::DatabasePaths::isolated_test(dir.path()),
        )
    });
    host.update(cx, |app, cx| {
        let switch = |app: &mut MultisoulApp, ws: Option<&str>| {
            app.desktop_workspace.active_id = ws.map(str::to_owned);
            app.staff.ws.reset_for_workspace(ws.map(str::to_owned));
        };
        switch(app, Some("B"));
        let (tx, permission) = mpsc::channel();
        app.handle_map_worker_ui_event(
            MapWorkerUiEvent::PermissionRequested {
                ws_id: "A".into(),
                request: WorkerPermissionRequest {
                    request_id: "p".into(),
                    map_id: "m".into(),
                    tool: "read".into(),
                    summary: "external file".into(),
                    reason: "outside project".into(),
                },
                reply_tx: tx,
            },
            cx,
        );
        assert_eq!(
            permission.try_recv(),
            Err(TryRecvError::Empty),
            "后台请求应等待原工作空间的用户决定"
        );
        assert!(
            app.staff.ws.visible_worker_requests().is_none(),
            "B 不能看到 A 的权限请求"
        );
        switch(app, Some("A"));
        assert_eq!(
            app.staff
                .ws
                .visible_worker_requests()
                .expect("A 的请求")
                .permissions
                .len(),
            1,
            "切回 A 恢复唯一待审批请求"
        );
        let (tx, question) = mpsc::channel();
        app.handle_map_worker_ui_event(
            MapWorkerUiEvent::QuestionRequested {
                ws_id: "A".into(),
                request: WorkerQuestionRequest {
                    question_id: "q".into(),
                    map_id: "m".into(),
                    items: vec![],
                },
                reply_tx: tx,
            },
            cx,
        );
        switch(app, None);
        switch(app, Some("B"));
        assert!(
            app.staff.ws.visible_worker_requests().is_none(),
            "B 不能看到 A 的提问"
        );
        assert_eq!(
            question.try_recv(),
            Err(TryRecvError::Empty),
            "切到总览不能丢弃问题"
        );
        switch(app, Some("A"));
        let run = serde_json::from_value(serde_json::json!({
            "map_id": "m", "run_id": "run", "backend": "claude", "status": "running",
            "started_at_ms":1, "last_activity_ms":2
        }))
        .expect("模拟切回后快照中的运行态");
        app.handle_map_worker_ui_event(
            MapWorkerUiEvent::RunUpdated {
                ws_id: "A".into(),
                run,
            },
            cx,
        );
        assert_eq!(
            app.staff.ws.map_worker_runs["m"].status,
            MapWorkerStatus::WaitingPermission,
            "运行快照不得覆盖待审批"
        );
        app.resolve_map_worker_permission("p", true, cx);
        assert_eq!(
            app.staff.ws.map_worker_runs["m"].status,
            MapWorkerStatus::WaitingQuestion,
            "尚有待答卡片时不能显示运行中"
        );
        app.resolve_map_worker_question("q", Some(vec![]), cx);
        assert_eq!(
            app.staff.ws.map_worker_runs["m"].status,
            MapWorkerStatus::Running,
            "所有请求都解决后恢复执行"
        );
        assert!(
            permission.try_recv().expect("收到审批").allowed,
            "允许决定应原路送达"
        );
        assert_eq!(
            question.try_recv().expect("收到答案").answers,
            Some(vec![]),
            "收到提交而非跳过"
        );
    });
}

/// 屏幕在 B，A 的 Worker 仍需查询自己的项目，以项目显示名解析后续写图的 area_id。
/// 两个空间各有一个项目，响应和目录都只能包含 A，不能泄露 B 的项目路径。
#[test]
fn worker_projects_follow_bound_workspace() {
    use super::super::workspace_staff::WorkspaceBrainCaller;
    use brain::staff::gate::MapWorkerBinding;
    use futures::FutureExt;
    let dir = tempfile::tempdir().expect("isolated app directory");
    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| {
        MultisoulApp::new_with_pty_factory_and_database_paths(
            cx,
            Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
            storage::DatabasePaths::isolated_test(dir.path()),
        )
    });
    host.update(cx, |app, cx| {
        app.desktop_workspace.active_id = Some("B".into());
        app.desktop_workspace.areas = ["A", "B"]
            .map(|id| storage::DesktopProjectArea {
                id: format!("area-{id}"),
                desktop_workspace_id: id.into(),
                project_key: id.into(),
                root: dir.path().join(id),
                display_name: format!("Project {id}"),
                added_at_unix_ms: 0,
                wallpaper: None,
            })
            .to_vec();
        let catalog = app.workspace_area_catalog_for("A");
        assert_eq!(
            catalog.name_of("area-A"),
            Some("Project A"),
            "后台写图可解析自己的项目"
        );
        assert!(
            catalog.name_of("area-B").is_none(),
            "不能借用前台的项目目录"
        );
        let caller = WorkspaceBrainCaller::MapWorker(MapWorkerBinding {
            desktop_workspace_id: "A".into(),
            map_id: "m".into(),
            run_id: "run".into(),
        });
        let result = app
            .execute_workspace_staff_op_for_caller(
                caller,
                norma::protocol::BrainOp::Projects,
                None,
                cx,
            )
            .expect("项目查询可用")
            .now_or_never()
            .expect("同步项目快照")
            .expect("项目查询成功");
        let value: serde_json::Value = serde_json::from_str(&result).expect("项目列表");
        assert_eq!(
            value["projects"][0]["area_id"], "area-A",
            "应查询 Worker 的工作空间"
        );
        assert_eq!(
            value["projects"].as_array().expect("数组").len(),
            1,
            "不能混入前台项目"
        );
        assert_eq!(
            app.workspace_projects_summary(cx)[0].area_id,
            "area-B",
            "前台列表仍来自 B"
        );
    });
}

/// 权限在后台过期后，原空间不能再展示过期卡片，也不能让迟到点击给出授权。
/// 将两个请求分属 A、B 中的同名图，只结束 A 的请求，检查 B 的通道与卡片仍存在。
#[test]
fn worker_expiry_only_removes_its_own_card() {
    let dir = tempfile::tempdir().expect("isolated app directory");
    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| {
        MultisoulApp::new_with_pty_factory_and_database_paths(
            cx,
            Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
            storage::DatabasePaths::isolated_test(dir.path()),
        )
    });
    host.update(cx, |app, cx| {
        app.staff.ws.reset_for_workspace(Some("B".into()));
        let mut channels = vec![];
        for ws in ["A", "B"] {
            let (reply_tx, rx) = mpsc::channel();
            channels.push(rx);
            app.handle_map_worker_ui_event(
                MapWorkerUiEvent::PermissionRequested {
                    ws_id: ws.into(),
                    request: WorkerPermissionRequest {
                        request_id: format!("p-{ws}"),
                        map_id: "m".into(),
                        tool: "read".into(),
                        summary: "external".into(),
                        reason: "outside".into(),
                    },
                    reply_tx,
                },
                cx,
            );
        }
        app.handle_map_worker_ui_event(
            MapWorkerUiEvent::RequestClosed {
                ws_id: "A".into(),
                id: "p-A".into(),
            },
            cx,
        );
        assert_eq!(
            app.staff
                .ws
                .visible_worker_requests()
                .expect("B 的请求")
                .permissions[0]
                .request_id,
            "p-B",
            "B 的同名图仍可审批"
        );
        app.staff.ws.reset_for_workspace(Some("A".into()));
        assert!(
            app.staff.ws.visible_worker_requests().is_none(),
            "切回时不再展示已过期的卡片"
        );
        app.resolve_map_worker_permission("p-A", true, cx);
        assert_eq!(
            channels[0].try_recv(),
            Err(TryRecvError::Disconnected),
            "过期后迟到点击无效"
        );
        assert_eq!(
            channels[1].try_recv(),
            Err(TryRecvError::Empty),
            "B 仍在等待本人的决定"
        );
    });
}

/// 未派发的图不能由幕僚自行授权，Start 和 Send 共用同一门禁。
#[test]
fn map_worker_super_cannot_authorize_a_pending_map() {
    use norma::protocol::MapWorkerAction;
    let dir = tempfile::tempdir().expect("隔离目录");
    let mut test = TestAppContext::single();
    let (host, cx) = test.add_window_view(|_, cx| {
        MultisoulApp::new_with_pty_factory_and_database_paths(
            cx,
            Box::new(|_, _, _, tx| Ok(Box::new(terminal::TestPtyBackend::echo(tx)))),
            storage::DatabasePaths::isolated_test(dir.path()),
        )
    });
    host.update(cx, |app, cx| {
        app.desktop_workspace.active_id = Some("ws".into());
        let map = serde_json::from_value(serde_json::json!({
            "id":"pending", "wish_id":"w", "destination_id":"dest",
            "revision":1, "nodes":[], "updated_at_ms":1
        }))
        .unwrap();
        app.staff.ws.maps.insert("pending".into(), map);
        for action in [
            MapWorkerAction::Start {
                map_id: "pending".into(),
                backend: None,
                model: None,
                effort: None,
                focus_node_id: None,
                prompt: None,
            },
            MapWorkerAction::Send {
                map_id: "pending".into(),
                text: "继续".into(),
                interrupt: false,
                focus_node_id: None,
            },
        ] {
            let error = app.execute_workspace_map_worker_action(action, cx).err();
            assert_eq!(
                error.as_deref(),
                Some(brain::lane::map_worker_continuation::PAUSE_REASON_UNAPPROVED)
            );
            assert!(!app.staff.ws.maps["pending"].execution_approved);
        }
    });
}

/// 只读图还剩一个就绪节点。模拟引擎首轮直接返回 end_turn，第二轮请求访问目录外文件。
/// 运行真实 Worker 线程与 ACP 管道，拒绝请求后应只有一份失败回执、一次审批、两个同会话回合。
#[test]
fn map_worker_reuses_session_after_end_turn_and_stops_on_denial() {
    use super::super::map_worker_loop::{run_worker_thread, WorkerThreadCtx};
    use super::super::map_worker_runtime::{MapWorkerLaunchSpec, WorkerCommand};
    use brain::knowledge_map::{create_map, WorkspaceAreaCatalog};
    use brain::session_store::WorkspaceSessionStore;
    use brain::staff::gate::Tokens;
    use brain::{Backend, BackendKind};
    use norma::protocol::{ChartMapPayload, MapNodeCategory, MapNodeInput, NodeActor};
    use std::sync::{atomic::Ordering, Arc};
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().expect("隔离目录");
    let root = dir.path().to_path_buf();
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
        destination_summary: "只读排查登录入口".into(),
        notes: String::new(),
        area_id: Some("project".into()),
        nodes: vec![
            node("login", MapNodeCategory::Research, NodeActor::Ai, vec![]),
            node(
                "dest",
                MapNodeCategory::Destination,
                NodeActor::Hitl,
                vec!["login".into()],
            ),
        ],
    };
    let catalog = WorkspaceAreaCatalog::from_pairs([("project", "Project")]);
    let (mut map, _) = create_map("map", "wish", payload, &catalog, 1, None).expect("建图");
    map.execution_approved = true;
    map.worker_config = Some(norma::protocol::MapWorkerConfig {
        grant: Some(norma::protocol::MapWorkerGrant {
            confirmed_goal: "限制操作范围".into(),
            restricted: Some(true),
            repository: None,
            project_roots: vec![root.clone()],
            confirmed_at_ms: 1,
        }),
        ..Default::default()
    });
    let store = Arc::new(WorkspaceSessionStore::new(root.join("state")));
    map.wish_id = store
        .staff_create_wish_versioned(
            "ws",
            norma::protocol::WishOwner::Agent,
            "测试".into(),
            None,
            None,
            None,
        )
        .expect("创建关联愿望")
        .0
        .id;
    store.save_map("ws", &map).expect("写入就绪图");
    let adapter = r#"
import json, sys
def send(data):
    print(json.dumps(dict(jsonrpc="2.0", **data)), flush=True)
turn = 0
for line in sys.stdin:
    req = json.loads(line)
    if 'id' not in req:
        continue
    method = req.get('method')
    result = {}
    if method == 'initialize':
        result = {'protocolVersion': 1, 'agentCapabilities': {}}
    if method == 'session/new':
        result = {'sessionId': 'worker'}
    if method == 'session/prompt':
        turn += 1
        if turn == 2:
            send(dict(id=99, method='session/request_permission', params=dict(
                sessionId='worker', toolCall=dict(name='Read', kind='read', rawInput=dict(file_path='/outside.txt')),
                options=[dict(kind='allow_once',optionId='yes'), dict(kind='reject_once',optionId='no')])))
            reply = json.loads(next(sys.stdin))
            assert reply['result']['outcome']['optionId'] == 'no'
        result = {'stopReason': 'end_turn'}
    send(dict(id=req['id'], result=result))
"#;
    let (ui_tx, events) = async_channel::unbounded();
    let (tx, inbox_rx) = mpsc::channel();
    let spec = MapWorkerLaunchSpec {
        ws_id: "ws".into(),
        map,
        wish: None,
        projects: vec![],
        project_roots: vec![root.clone()],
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
    };
    let ctx = WorkerThreadCtx {
        spec,
        run_id: "test-run".into(),
        token: "isolated".into(),
        inbox_rx,
        turn_cancel: Default::default(),
        shutdown: Default::default(),
        queued: Default::default(),
        shared_repo: false,
    };
    let cancel = ctx.turn_cancel.clone();
    let shutdown = ctx.shutdown.clone();
    let worker = std::thread::spawn(move || run_worker_thread(ctx));
    let mut approvals = 0;
    let mut turns = 0;
    let mut reports = vec![];
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        match events.try_recv() {
            Ok(MapWorkerUiEvent::PermissionRequested { reply_tx, .. }) => {
                approvals += 1;
                let _ = reply_tx
                    .send(brain::acp::worker_hosts::WorkerPermissionReply { allowed: false });
            }
            Ok(MapWorkerUiEvent::TraceAppended { entry, .. })
                if entry.kind == norma::protocol::MapWorkerTraceKind::TurnEnd =>
            {
                turns += 1
            }
            Ok(MapWorkerUiEvent::TurnFinished { run, error, .. }) => {
                reports.push((run.status, error));
                shutdown.store(true, Ordering::Release);
                let _ = tx.send(WorkerCommand::Shutdown);
            }
            Ok(MapWorkerUiEvent::Exited { .. }) | Err(async_channel::TryRecvError::Closed) => break,
            Err(async_channel::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(10))
            }
            _ => {}
        }
    }
    shutdown.store(true, Ordering::Release);
    cancel.store(true, Ordering::Release);
    let _ = tx.send(WorkerCommand::Shutdown);
    worker.join().expect("回收 Worker");
    assert_eq!(
        reports,
        vec![(
            MapWorkerStatus::Failed,
            Some("staff.map_worker.request_declined".into())
        )],
        "中间不应回报暂停或成功"
    );
    assert_eq!(approvals, 1, "拒绝后不再申请");
    assert_eq!(turns, 2, "首轮结束后必须复用会话，且拒绝后不再继续");
}
