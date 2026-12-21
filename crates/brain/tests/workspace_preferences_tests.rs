//! 工作空间级幕僚偏好独立存储、跨空间隔离、软重置保留与真实 ACP 子进程按模型探测能力目录测试。

use brain::acp::client::{AcpError, AcpSession, SessionOptions};
use brain::backend::{Backend, BackendKind};
use brain::discover_backend_catalog;
use brain::session_store::preferences::{WorkspaceModelOverride, WorkspaceStaffPreferences};
use brain::session_store::WorkspaceSessionStore;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

fn write_fake_catalog_acp(dir: &std::path::Path) -> PathBuf {
    let script = dir.join("fake_catalog_acp.py");
    let body = r#"#!/usr/bin/env python3
import json, os, sys

LOG = os.environ.get("FAKE_ACP_LOG", "")
def log(msg):
    if LOG:
        with open(LOG, "a", encoding="utf-8") as f:
            f.write(msg + "\n")

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

MODEL_EFFORTS = {
    "model-pro": [
        {"value": "low", "name": "Low"},
        {"value": "medium", "name": "Medium"},
        {"value": "high", "name": "High"},
        {"value": "xhigh", "name": "Extra High"},
    ],
    "model-lite": [
        {"value": "low", "name": "Low"},
        {"value": "medium", "name": "Medium"},
    ],
    "model-fixed": [],
}

def config_options(active_model, active_effort):
    opts = [{
        "id": "model",
        "category": "model",
        "currentValue": active_model,
        "options": [
            {"value": "model-pro", "name": "Model Pro"},
            {"value": "model-lite", "name": "Model Lite"},
            {"value": "model-fixed", "name": "Model Fixed"},
        ],
    }]
    efforts = MODEL_EFFORTS.get(active_model, [])
    if efforts:
        opts.append({
            "id": "thought_level",
            "category": "thought_level",
            "currentValue": active_effort or efforts[0]["value"],
            "options": efforts,
        })
    return opts

active_model = "model-pro"
active_effort = "medium"

for line in sys.stdin:
    msg = json.loads(line)
    method, mid = msg.get("method"), msg.get("id")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "s1", "configOptions": config_options(active_model, active_effort)}})
    elif method == "session/set_mode":
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/set_config_option":
        cid = msg["params"]["configId"]
        val = msg["params"]["value"]
        log(f"set_config:{cid}={val}")
        if cid == "model":
            if val not in MODEL_EFFORTS:
                send({"jsonrpc": "2.0", "id": mid, "error": {"code": -32602, "message": "unknown model"}})
                continue
            active_model = val
            efforts = MODEL_EFFORTS[val]
            active_effort = efforts[0]["value"] if efforts else None
            send({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": config_options(active_model, active_effort)}})
        elif cid == "thought_level":
            valid = [e["value"] for e in MODEL_EFFORTS.get(active_model, [])]
            if val not in valid:
                send({"jsonrpc": "2.0", "id": mid, "error": {"code": -32602, "message": "unsupported effort"}})
                continue
            active_effort = val
            send({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": config_options(active_model, active_effort)}})
        else:
            send({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": config_options(active_model, active_effort)}})
    elif method == "session/prompt":
        text = "".join(p.get("text", "") for p in msg["params"]["prompt"])
        log(f"prompt:{active_model}:{active_effort}:{text}")
        send({"jsonrpc": "2.0", "method": "session/update", "params": {
            "sessionId": "s1",
            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"OK({active_model}/{active_effort})"}}
        }})
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn"}})
"#;
    fs::write(&script, body).expect("write fake catalog acp");
    script
}

/// 场景：工作空间 A/B 各自独立保存和恢复幕僚模型偏好，软重置会话不清除模型偏好，损坏文件显式报错。
/// 数据构造：隔离临时目录建两个工作空间 ws-a、ws-b；给 ws-a 写入 Codex 与 Claude 两套覆写，给 ws-b 留默认。
/// 执行过程：保存、重载、执行 soft_reset_session、恢复默认、写入非法 JSON 后重读。
/// 预期结果：ws-a 持久保留且不污染 ws-b；soft_reset 保留偏好；恢复默认移除条目；损坏 JSON 返回 Err(InvalidData)。
#[test]
fn workspace_preferences_persist_independently_and_survive_soft_reset() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = WorkspaceSessionStore::new(dir.path().to_path_buf());
    let _ = store.load_or_init_session("ws-a").expect("init ws-a");
    let _ = store.load_or_init_session("ws-b").expect("init ws-b");

    let mut prefs_a = WorkspaceStaffPreferences::default();
    prefs_a.set_for_backend(
        BackendKind::Codex,
        WorkspaceModelOverride {
            model: Some("gpt-6.3-astra".into()),
            effort: Some("xhigh".into()),
        },
        100,
    );
    prefs_a.set_for_backend(
        BackendKind::ClaudeCode,
        WorkspaceModelOverride {
            model: Some("sonnet".into()),
            effort: None,
        },
        101,
    );
    store
        .save_preferences("ws-a", &prefs_a)
        .expect("save ws-a prefs");

    let reloaded_a = store.load_preferences("ws-a").expect("reload ws-a");
    let reloaded_b = store.load_preferences("ws-b").expect("reload ws-b");
    assert_eq!(
        reloaded_a.for_backend(BackendKind::Codex),
        WorkspaceModelOverride {
            model: Some("gpt-6.3-astra".into()),
            effort: Some("xhigh".into()),
        },
        "ws-a 的 Codex 覆写应完整落盘恢复"
    );
    assert_eq!(
        reloaded_a
            .for_backend(BackendKind::ClaudeCode)
            .model
            .as_deref(),
        Some("sonnet"),
        "ws-a 的不同后端覆写应分桶互不覆盖"
    );
    assert!(
        reloaded_b.for_backend(BackendKind::Codex).is_default(),
        "ws-b 必须保持默认，不受 ws-a 影响"
    );

    let _ = store.soft_reset_session("ws-a").expect("soft reset");
    let after_reset = store
        .load_preferences("ws-a")
        .expect("reload after soft reset");
    assert_eq!(
        after_reset.for_backend(BackendKind::Codex).model.as_deref(),
        Some("gpt-6.3-astra"),
        "上下文软重置不得清除工作空间已保存的模型偏好"
    );

    let mut cleared = after_reset;
    cleared.set_for_backend(BackendKind::Codex, WorkspaceModelOverride::default(), 200);
    store
        .save_preferences("ws-a", &cleared)
        .expect("clear codex");
    let restored = store.load_preferences("ws-a").expect("reload restored");
    assert!(
        restored.for_backend(BackendKind::Codex).is_default(),
        "恢复默认后 Codex 覆写应归空"
    );
    assert_eq!(
        restored
            .for_backend(BackendKind::ClaudeCode)
            .model
            .as_deref(),
        Some("sonnet"),
        "清除 Codex 默认不得误删 Claude 的工作空间覆写"
    );

    fs::write(store.preferences_path("ws-b"), b"{corrupt").expect("corrupt json");
    let err = store
        .load_preferences("ws-b")
        .expect_err("损坏偏好文件必须返回错误以便显式提示");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}

/// 场景：通过真实 ACP 管道探测按模型区分的真实强度档位，并核对实际 `session/set_config_option` 请求与非法配置的严格拒绝。
/// 数据构造：Python 假 ACP 提供 3 个模型：model-pro（4 档）、model-lite（2 档）、model-fixed（0 档不支持强度）。
/// 执行过程：调用 `discover_backend_catalog`，随后分别用合法覆盖与非法强度建立 `AcpSession`。
/// 预期结果：
///   - 正断言：3 个模型各自得到真实不同的强度列表（4 / 2 / 0）；合法覆写下发正确 configId/value 并返回 `OK(model-lite/low)`；
///   - 负断言：为 model-fixed 传 strict_effort=true + "high" 返回 `AcpError::ConfigRejected`。
#[test]
fn discover_backend_catalog_probes_per_model_efforts_and_strict_handshake_enforces_them() {
    let dir = tempfile::tempdir().expect("tempdir");
    let script = write_fake_catalog_acp(dir.path());
    let log_path = dir.path().join("acp.log");
    let backend = Backend {
        kind: BackendKind::Antigravity,
        program: "python3".into(),
        args: vec![script.display().to_string()],
    };
    let env = vec![
        ("HOME".into(), dir.path().display().to_string()),
        ("FAKE_ACP_LOG".into(), log_path.display().to_string()),
    ];

    let catalog =
        discover_backend_catalog(&backend, dir.path().into(), env.clone()).expect("discover");
    assert_eq!(catalog.models.len(), 3, "应发现全部 3 个模型");
    assert_eq!(
        catalog.models[0].efforts.len(),
        4,
        "model-pro 应有 4 档强度"
    );
    assert_eq!(
        catalog.models[1].efforts.len(),
        2,
        "model-lite 应通过按模型探测缩减为 2 档强度"
    );
    assert!(
        catalog.models[2].efforts.is_empty(),
        "model-fixed 不支持强度，档位必须为空"
    );

    let ok_opts = SessionOptions {
        kind: BackendKind::Antigravity,
        program: "python3".into(),
        args: vec![script.display().to_string()],
        cwd: dir.path().into(),
        env: env.clone(),
        meta: None,
        mode: Some("default".into()),
        model: Some("model-lite".into()),
        effort: Some("low".into()),
        effort_config_id: catalog.effort_config_id.clone(),
        strict_model: true,
        strict_effort: true,
        handshake_timeout: Duration::from_secs(5),
        staff_shell: None,
        staff_sandbox: None,
        deny_all_permissions: false,
    };
    let mut session =
        AcpSession::start_staff_cancellable(&ok_opts, &AtomicBool::new(false)).expect("start ok");
    let reply = session
        .prompt(
            "hello",
            &AtomicBool::new(false),
            Duration::from_secs(5),
            &mut |_| {},
        )
        .expect("prompt");
    assert_eq!(
        reply, "OK(model-lite/low)",
        "实际会话请求必须使用覆写后的模型与强度"
    );

    let bad_opts = SessionOptions {
        model: Some("model-fixed".into()),
        effort: Some("high".into()),
        ..ok_opts
    };
    let err = AcpSession::start_staff_cancellable(&bad_opts, &AtomicBool::new(false))
        .err()
        .expect("对不支持强度的模型显式强设强度必须报错");
    assert!(
        matches!(
            err,
            AcpError::ConfigRejected {
                ref config_id,
                ref value,
                ..
            } if config_id == "thought_level" && value == "high"
        ),
        "应返回结构化 ConfigRejected，实际：{err:?}"
    );
}
