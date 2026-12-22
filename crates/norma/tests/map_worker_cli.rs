//! 推进图唯一 ACP Worker CLI 与协议兼容性测试。

use norma::cli::parse_command_from;
use norma::protocol::{
    BrainOp, CardCommand, KnowledgeMap, MapWorkerAction, MapWorkerConfig, MapWorkerRun,
    MapWorkerStatus, NodeStatus, StaffMapOp,
};

/// 场景：CLI 解析 `norma brain map set-node-status --status running` 与 `map worker start/send/cancel/status`。
/// 数据构造：构造各子命令参数切片并注入固定测试 token。
/// 执行过程：调用 `parse_command_from` 解析为 `CardCommand::Brain`。
/// 预期结果：正断言各字段精确还原；负断言 `send` 不带 `--interrupt` 时 `interrupt == false`。
#[test]
fn cli_parses_map_worker_commands_and_running_status() {
    let parsed_running = parse_command_from([
        "norma",
        "brain",
        "--token",
        "tok",
        "map",
        "set-node-status",
        "map-1",
        "--rev",
        "3",
        "--node",
        "n1",
        "--status",
        "running",
    ])
    .expect("应允许 CLI 传入 --status running 供 MapWorker 使用");
    match parsed_running {
        CardCommand::Brain { op, .. } => match *op {
            BrainOp::Map {
                op:
                    StaffMapOp::SetNodeStatus {
                        map_id,
                        expected_revision,
                        node_id,
                        status,
                        ..
                    },
            } => {
                assert_eq!(map_id, "map-1", "map_id 必须一致");
                assert_eq!(expected_revision, 3, "expected_revision 必须一致");
                assert_eq!(node_id, "n1", "node_id 必须一致");
                assert_eq!(status, NodeStatus::Running, "状态必须解析为 Running");
            }
            other => panic!("期望 SetNodeStatus，实际收到：{other:?}"),
        },
        other => panic!("期望 Brain 命令，实际收到：{other:?}"),
    }

    let parsed_start = parse_command_from([
        "norma",
        "brain",
        "--token",
        "tok",
        "map",
        "worker",
        "start",
        "map-1",
        "--backend",
        "codex",
        "--model",
        "gpt-5",
        "--effort",
        "high",
        "--node",
        "n2",
        "--prompt",
        "开始执行",
    ])
    .expect("应成功解析 map worker start");
    match parsed_start {
        CardCommand::Brain { op, .. } => assert_eq!(
            *op,
            BrainOp::Map {
                op: StaffMapOp::Worker {
                    action: MapWorkerAction::Start {
                        map_id: "map-1".into(),
                        backend: Some("codex".into()),
                        model: Some("gpt-5".into()),
                        effort: Some("high".into()),
                        focus_node_id: Some("n2".into()),
                        prompt: Some("开始执行".into()),
                    }
                }
            },
            "map worker start 字段必须完整透传"
        ),
        other => panic!("期望 Brain 命令，实际收到：{other:?}"),
    }

    let parsed_send = parse_command_from([
        "norma",
        "brain",
        "--token",
        "tok",
        "map",
        "worker",
        "send",
        "map-1",
        "--text",
        "补充说明",
    ])
    .expect("应成功解析 map worker send");
    match parsed_send {
        CardCommand::Brain { op, .. } => assert_eq!(
            *op,
            BrainOp::Map {
                op: StaffMapOp::Worker {
                    action: MapWorkerAction::Send {
                        map_id: "map-1".into(),
                        text: "补充说明".into(),
                        interrupt: false,
                        focus_node_id: None,
                    }
                }
            },
            "不带 --interrupt 时必须默认排队（interrupt=false）"
        ),
        other => panic!("期望 Brain 命令，实际收到：{other:?}"),
    }

    let parsed_cancel = parse_command_from([
        "norma", "brain", "--token", "tok", "map", "worker", "cancel", "map-1",
    ])
    .expect("应成功解析 map worker cancel");
    match parsed_cancel {
        CardCommand::Brain { op, .. } => assert_eq!(
            *op,
            BrainOp::Map {
                op: StaffMapOp::Worker {
                    action: MapWorkerAction::Cancel {
                        map_id: "map-1".into()
                    }
                }
            },
            "map worker cancel 必须携带正确 map_id"
        ),
        other => panic!("期望 Brain 命令，实际收到：{other:?}"),
    }
}

/// 场景：旧版无 `worker_config` 字段的 `KnowledgeMap` JSON 与新版 `MapWorkerRun` 的序列化兼容性。
/// 数据构造：不含 `worker_config` 的历史 JSON 与包含 `MapWorkerConfig` 的新 JSON。
/// 执行过程：反序列化并核对默认字段与 `is_active()` 边界。
/// 预期结果：历史 JSON `worker_config == None`；`Running`/`WaitingPermission`/`WaitingQuestion` 为活跃，其余为非活跃。
#[test]
fn map_worker_protocol_backward_compatible_and_active_states() {
    let legacy_json = r#"{
        "id": "m1",
        "wish_id": "w1",
        "destination_id": "dest",
        "revision": 2,
        "nodes": [],
        "updated_at_ms": 100
    }"#;
    let map: KnowledgeMap =
        serde_json::from_str(legacy_json).expect("历史 KnowledgeMap JSON 必须无损反序列化");
    assert_eq!(
        map.worker_config, None,
        "历史地图缺少 worker_config 应默认 None"
    );

    let cfg = MapWorkerConfig {
        grant: None,
        backend: "claude".into(),
        model: Some("opus".into()),
        effort: None,
    };
    let run = MapWorkerRun {
        activity: None,
        attempt_id: None,
        run_id: "run-1".into(),
        map_id: "m1".into(),
        status: MapWorkerStatus::WaitingPermission,
        backend: cfg.backend.clone(),
        model: cfg.model.clone(),
        effort: cfg.effort.clone(),
        active_focus_node_id: Some("n1".into()),
        started_at_ms: 10,
        last_activity_ms: 20,
        last_summary: None,
        last_error: None,
        pause_reason: None,
        no_progress_continues: 2,
        queued_messages: 1,
    };
    let roundtrip: MapWorkerRun =
        serde_json::from_str(&serde_json::to_string(&run).expect("序列化成功"))
            .expect("反序列化成功");
    assert_eq!(roundtrip, run, "MapWorkerRun 往返序列化必须一致");
    assert!(
        MapWorkerStatus::Running.is_active()
            && MapWorkerStatus::WaitingPermission.is_active()
            && MapWorkerStatus::WaitingQuestion.is_active(),
        "运行中与挂起等待审批/提问状态必须视为活跃"
    );
    assert!(
        !MapWorkerStatus::Idle.is_active()
            && !MapWorkerStatus::PausedHitl.is_active()
            && !MapWorkerStatus::Failed.is_active()
            && !MapWorkerStatus::Completed.is_active(),
        "空闲、HITL 暂停、失败与完成态不得视为活跃"
    );
}
