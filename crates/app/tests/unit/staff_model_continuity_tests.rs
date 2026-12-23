//! 真实 ACP 子进程多轮发送快照、模型/强度切换、策略恢复与上下文连续性验证测试。

use super::{
    build_workspace_staff_session_options, localize_workspace_turn_error, WorkspaceTurnSessionSpec,
};
use crate::app::brain_host::BrainSettings;
use brain::acp::client::{AcpError, AcpSession};
use brain::lane::workspace_prompt::{build_workspace_prompt, WorkspacePromptInput};
use brain::session_store::preferences::{WorkspaceModelOverride, WorkspaceStaffPreferences};
use brain::session_store::WorkspaceSessionStore;
use brain::{Backend, BackendKind, Strategy};
use norma::protocol::{ReplyStatus, ReplyTrigger, StaffReply, TaskMessage};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// 场景：核对真实 ACP 管道下 3 轮连续对话的实际 `session/set_config_option` 请求、上下文连续性与非法配置拒绝提示。
/// 数据构造：隔离假 ACP Python 脚本记录每轮 `set_config` 与 `prompt` 原文；Antigravity 后端策略 Quality（默认 high）。
/// 执行过程：
///   - 第 1 轮默认策略发 `SECRET_CONTEXT_1`；
///   - 切工作空间覆写 `(model-lite, low)` 后第 2 轮发 `FOLLOW_UP_2`；
///   - 恢复默认 `(None, None)` 后第 3 轮发 `AFTER_RESTORE_3`；
///   - 最后传入非法覆写 `(model-fixed, high)` 验证显式 `ConfigRejected` 国际化报错。
///
/// 预期结果：
///   - 第 1 轮下发默认策略 `thought_level=high`；
///   - 第 2 轮下发 `model=model-lite` + `thought_level=low` 且 prompt 仍含 `SECRET_CONTEXT_1` 与第 1 轮回复（上下文连续）；
///   - 第 3 轮恢复默认策略 `thought_level=high` 且 prompt 含前两轮历史；
///   - 非法覆写返回 `AcpError::ConfigRejected` 并转为可读国际化错误。
#[test]
fn real_acp_requests_honor_snapshots_restore_strategy_and_keep_context_continuity() {
    let dir = tempfile::tempdir().expect("tempdir");
    let script = dir.path().join("fake_turn_acp.py");
    let log_path = dir.path().join("requests.log");
    std::fs::write(
        &script,
        r#"#!/usr/bin/env python3
import json, os, sys
LOG = os.environ["TURN_LOG"]
def log(s):
    with open(LOG, "a", encoding="utf-8") as f:
        f.write(s.replace("\n", " ") + "\n")
def send(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()
cur_model, cur_effort = "default-m", "default-e"
for line in sys.stdin:
    m = json.loads(line)
    method, mid = m.get("method"), m.get("id")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "s-turn"}})
    elif method == "session/set_mode":
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/set_config_option":
        cid, val = m["params"]["configId"], m["params"]["value"]
        log(f"CONFIG {cid}={val}")
        if cid == "thought_level" and cur_model == "model-fixed":
            send({"jsonrpc": "2.0", "id": mid, "error": {"code": -32602, "message": "not offered"}})
            continue
        if cid == "model": cur_model = val
        if cid == "thought_level": cur_effort = val
        send({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": []}})
    elif method == "session/prompt":
        text = "".join(p.get("text", "") for p in m["params"]["prompt"])
        log(f"PROMPT model={cur_model} effort={cur_effort} len={len(text)} has1={'SECRET_CONTEXT_1' in text} hasR1={'REPLY_ONE' in text} has2={'FOLLOW_UP_2' in text}")
        reply = "REPLY_ONE" if "SECRET_CONTEXT_1" in text and "FOLLOW_UP_2" not in text else f"REPLY({cur_model}/{cur_effort})"
        send({"jsonrpc": "2.0", "method": "session/update", "params": {
            "sessionId": "s-turn",
            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}}
        }})
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn"}})
"#,
    )
    .expect("write script");

    let store = WorkspaceSessionStore::new(dir.path().join("brain"));
    let meta = store.load_or_init_session("ws-real").expect("init");
    let sandbox = store.sandbox_dir("ws-real").expect("sandbox");
    let backend = Backend {
        kind: BackendKind::Antigravity,
        program: "python3".into(),
        args: vec![script.display().to_string()],
    };
    let settings = BrainSettings {
        enabled: true,
        backend: Some(BackendKind::Antigravity),
        strategy: Strategy::Quality,
        ..BrainSettings::default()
    };
    let base_env = vec![
        ("HOME".into(), dir.path().display().to_string()),
        ("TURN_LOG".into(), log_path.display().to_string()),
    ];

    let run_turn = |user_text: &str, prefs: &WorkspaceStaffPreferences, round: u64| -> String {
        store
            .append_message(
                "ws-real",
                TaskMessage::User {
                    text: user_text.into(),
                },
                None,
                None,
            )
            .expect("append user");
        let records =
            brain::session_store::segments::read_page(&store.workspace_dir("ws-real"), None, 60)
                .expect("read page");
        let (prompt_text, _) = build_workspace_prompt(
            &WorkspacePromptInput {
                meta: &meta,
                projects: &[],
                wishes: &[],
                maps: &[],
                focused_map_id: None,
                recent_records: &records,
                invoked_skill: None,
                norma_bin: Path::new("/bin/norma"),
            },
            None,
        );
        let opts = build_workspace_staff_session_options(WorkspaceTurnSessionSpec {
            workspace_id: "ws-real",
            backend: &backend,
            settings: &settings,
            prefs_snapshot: prefs,
            catalog: None,
            sandbox_dir: sandbox.clone(),
            project_roots: &[],
            base_env: &base_env,
            staff_token: "tok",
        })
        .expect("build options");
        let mut session =
            AcpSession::start_workspace_staff_cancellable(&opts, &AtomicBool::new(false))
                .expect("start");
        let reply_text = session
            .prompt(
                &prompt_text,
                &AtomicBool::new(false),
                Duration::from_secs(5),
                &mut |_| {},
            )
            .expect("prompt");
        let mut staff_reply = StaffReply::new(round, ReplyTrigger::User);
        staff_reply.push_text(&reply_text);
        staff_reply.finish(ReplyStatus::Done, 10);
        store
            .append_message("ws-real", TaskMessage::Staff(staff_reply), None, None)
            .expect("append reply");
        reply_text
    };

    // 第 1 轮：默认偏好 -> Quality 策略 high
    let default_prefs = WorkspaceStaffPreferences::default();
    assert_eq!(run_turn("SECRET_CONTEXT_1", &default_prefs, 1), "REPLY_ONE");

    // 第 2 轮：覆写 model-lite + low -> 应继承第 1 轮上下文并切换实际请求参数
    let mut custom_prefs = WorkspaceStaffPreferences::default();
    custom_prefs.set_for_backend(
        BackendKind::Antigravity,
        WorkspaceModelOverride {
            model: Some("model-lite".into()),
            effort: Some("low".into()),
        },
        10,
    );
    assert_eq!(
        run_turn("FOLLOW_UP_2", &custom_prefs, 2),
        "REPLY(model-lite/low)",
        "第 2 轮实际请求必须使用覆写后的模型和强度"
    );

    // 第 3 轮：恢复默认 -> 沿用 Quality 策略 high 且上下文连续
    assert_eq!(
        run_turn("AFTER_RESTORE_3", &default_prefs, 3),
        "REPLY(default-m/high)",
        "恢复默认后应沿用策略强度 high"
    );

    let log_text = std::fs::read_to_string(&log_path).expect("read log");
    let prompt_lines: Vec<_> = log_text
        .lines()
        .filter(|l| l.starts_with("PROMPT "))
        .collect();
    assert_eq!(prompt_lines.len(), 3, "应实际发出 3 轮 ACP prompt");
    assert!(
        prompt_lines[0].contains("effort=high"),
        "第 1 轮应按 Quality 策略发 high：{}",
        prompt_lines[0]
    );
    assert!(
        prompt_lines[1].contains("model=model-lite effort=low")
            && prompt_lines[1].contains("has1=True")
            && prompt_lines[1].contains("hasR1=True"),
        "第 2 轮必须同时命中新配置与第 1 轮完整上下文：{}",
        prompt_lines[1]
    );
    assert!(
        prompt_lines[2].contains("effort=high")
            && prompt_lines[2].contains("has1=True")
            && prompt_lines[2].contains("has2=True"),
        "第 3 轮恢复默认后必须保留前两轮全部上下文：{}",
        prompt_lines[2]
    );

    // 第 4 项：显式覆写不受支持的强度，握手必须显式返回 ConfigRejected 并转为可读提示
    let mut bad_prefs = WorkspaceStaffPreferences::default();
    bad_prefs.set_for_backend(
        BackendKind::Antigravity,
        WorkspaceModelOverride {
            model: Some("model-fixed".into()),
            effort: Some("high".into()),
        },
        20,
    );
    let bad_opts = build_workspace_staff_session_options(WorkspaceTurnSessionSpec {
        workspace_id: "ws-real",
        backend: &backend,
        settings: &settings,
        prefs_snapshot: &bad_prefs,
        catalog: None,
        sandbox_dir: sandbox,
        project_roots: &[],
        base_env: &base_env,
        staff_token: "tok",
    })
    .expect("build bad options");
    let err = AcpSession::start_workspace_staff_cancellable(&bad_opts, &AtomicBool::new(false))
        .err()
        .expect("后端拒绝显式强度覆写时必须失败");
    assert!(
        matches!(err, AcpError::ConfigRejected { .. }),
        "必须返回 ConfigRejected，实际：{err:?}"
    );
    let localized = localize_workspace_turn_error(&err);
    assert_eq!(
        localized,
        ui::i18n::message(
            "staff.model.apply_failed",
            &[
                ("config", "thought_level".into()),
                ("value", "high".into()),
                (
                    "reason",
                    "适配器返回错误：{\"code\":-32602,\"message\":\"not offered\"}".into()
                ),
            ],
        ),
        "ConfigRejected 必须映射为精确国际化错误提示"
    );
}

/// 场景：验证 `build_workspace_staff_session_options` 在全部 4 个后端上均解除幕僚沙盒限制并透传最高权限模式。
/// 数据构造：两个项目根与默认 `BrainSettings`，分别构造 Antigravity、ClaudeCode、Codex、OpenCode 的 `Backend`。
/// 执行过程：逐一调用 `build_workspace_staff_session_options`。
/// 预期结果：
///   - 正断言：各后端的 `meta`/`mode` 严格匹配 `workspace_staff_session_meta`/`workspace_staff_session_mode`；
///   - 负断言：所有后端的 `staff_shell`、`staff_sandbox` 均为 `None`，`deny_all_permissions` 均为 `false`。
#[test]
fn build_workspace_staff_session_options_unrestricts_all_backends() {
    let project_roots = vec![PathBuf::from("/work/repo-a"), PathBuf::from("/work/repo-b")];
    let prefs = WorkspaceStaffPreferences::default();
    let sandbox_dir = PathBuf::from("/tmp/ws-sandbox");
    for kind in [
        BackendKind::Antigravity,
        BackendKind::ClaudeCode,
        BackendKind::Codex,
        BackendKind::OpenCode,
    ] {
        let backend = Backend {
            kind,
            program: "fake".into(),
            args: vec![],
        };
        let settings = BrainSettings {
            enabled: true,
            backend: Some(kind),
            strategy: Strategy::Auto,
            ..BrainSettings::default()
        };
        let opts = build_workspace_staff_session_options(WorkspaceTurnSessionSpec {
            workspace_id: "ws-unrestricted",
            backend: &backend,
            settings: &settings,
            prefs_snapshot: &prefs,
            catalog: None,
            sandbox_dir: sandbox_dir.clone(),
            project_roots: &project_roots,
            base_env: &[],
            staff_token: "staff-tok",
        })
        .expect("build options should succeed");
        assert!(
            opts.staff_shell.is_none(),
            "{kind:?} 工作空间幕僚不得挂载 staff_shell 门禁"
        );
        assert!(
            opts.staff_sandbox.is_none(),
            "{kind:?} 工作空间幕僚不得挂载 staff_sandbox 门禁"
        );
        assert!(
            !opts.deny_all_permissions,
            "{kind:?} 工作空间幕僚不得设置 deny_all_permissions"
        );
        assert_eq!(
            opts.meta,
            brain::backend::workspace_staff_session_meta(
                kind,
                opts.model.as_deref(),
                &project_roots,
            ),
            "{kind:?} meta 必须与 workspace_staff_session_meta 一致"
        );
        assert_eq!(
            opts.mode.as_deref(),
            brain::backend::workspace_staff_session_mode(kind),
            "{kind:?} mode 必须与 workspace_staff_session_mode 一致"
        );
    }
}
