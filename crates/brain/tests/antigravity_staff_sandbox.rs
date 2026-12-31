//! Antigravity 幕僚沙盒白名单、WorkspaceStaff 隔离角色与端到端实测。

use brain::acp::client::{AcpSession, SessionOptions};
use brain::acp::staff_shell::{
    managed_brain_skill_dir, staff_read_allowed_in_policy, staff_write_allowed_in_policy,
    StaffSandboxPolicy,
};
use brain::acp::trace::{TraceItem, TraceKind};
use brain::BackendKind;
use norma::orchestration::{CliHomeOverrides, InstallPaths, OrchestrationProvider};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// 场景：幕僚与 MapWorker 自动把当前后端托管的 `norma-brain` 技能叶子目录加入只读白名单，
/// 同时拒绝同级其他技能、写操作、非法 `HOME` 与落入 `brain_state_root` 的路径。
///
/// 数据构造：隔离 `HOME` 下写入 `.gemini/config/skills/norma-brain/SKILL.md` 与 `.gemini/config/skills/other/SKILL.md`。
/// 执行过程：调用 `managed_brain_skill_dir` 与 `StaffSandboxPolicy::push_managed_brain_skill`，分别测试读/写/空 HOME/状态根覆盖。
/// 预期结果：
///   - 正断言：`norma-brain/SKILL.md` 只读放行；四后端均映射到各自 `InstallPaths::brain_skill_path` 叶子目录；
///   - 负断言：`other/SKILL.md` 不放行；写入 `norma-brain/SKILL.md` 被拒绝；空或相对 `HOME` 返回 `None`；落入 `brain_state_root` 仍被拦截。
#[test]
fn managed_brain_skill_dir_allows_only_backend_norma_brain_readonly() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    let proj = tmp.path().join("proj");
    let brain_root = tmp.path().join("brain");
    let sandbox = brain_root.join("workspaces/ws1/sandbox");
    let agy_skills = home.join(".gemini/config/skills");
    let agy_brain = agy_skills.join("norma-brain");
    let agy_other = agy_skills.join("other");
    for d in [&proj, &sandbox, &agy_brain, &agy_other] {
        std::fs::create_dir_all(d).expect("mkdir");
    }
    std::fs::write(agy_brain.join("SKILL.md"), "brain").expect("write");
    std::fs::write(agy_other.join("SKILL.md"), "other").expect("write");

    let env = vec![("HOME".into(), home.display().to_string())];
    assert_eq!(
        managed_brain_skill_dir(BackendKind::Antigravity, &env).as_deref(),
        Some(agy_brain.as_path()),
        "Antigravity 必须精确映射到 ~/.gemini/config/skills/norma-brain 叶子目录"
    );

    let paths = InstallPaths::for_home_bundle_bin_and_env(
        &home,
        Path::new("/"),
        &CliHomeOverrides::default(),
    );
    for (kind, provider) in [
        (BackendKind::ClaudeCode, OrchestrationProvider::Claude),
        (BackendKind::Codex, OrchestrationProvider::Codex),
        (BackendKind::OpenCode, OrchestrationProvider::OpenCode),
        (BackendKind::Antigravity, OrchestrationProvider::Antigravity),
    ] {
        let expected = paths
            .brain_skill_path(provider)
            .and_then(|p| p.parent().map(Path::to_path_buf));
        assert_eq!(
            managed_brain_skill_dir(kind, &env),
            expected,
            "{kind:?} 必须与 InstallPaths::brain_skill_path 所在目录一致"
        );
    }

    assert_eq!(
        managed_brain_skill_dir(BackendKind::Antigravity, &[("HOME".into(), "".into())]),
        None,
        "空 HOME 必须 fail-closed 返回 None"
    );
    assert_eq!(
        managed_brain_skill_dir(
            BackendKind::Antigravity,
            &[("HOME".into(), "relative/home".into())],
        ),
        None,
        "相对路径 HOME 必须 fail-closed 返回 None"
    );

    let mut policy = StaffSandboxPolicy {
        norma_bin: PathBuf::from("/bin/norma"),
        sandbox_dir: sandbox.clone(),
        project_roots: vec![proj],
        extra_readonly_roots: Vec::new(),
        brain_state_root: Some(brain_root),
        allow_write: true,
    };
    policy.push_managed_brain_skill(BackendKind::Antigravity, &env);
    policy.push_managed_brain_skill(BackendKind::Antigravity, &env);
    assert_eq!(
        policy.extra_readonly_roots.len(),
        1,
        "重复注入同一托管技能目录应去重"
    );
    assert!(
        staff_read_allowed_in_policy(
            &json!({"file_path": agy_brain.join("SKILL.md")}),
            &policy,
            &sandbox,
        ),
        "托管 norma-brain/SKILL.md 必须允许只读"
    );
    assert!(
        !staff_write_allowed_in_policy(
            &json!({"file_path": agy_brain.join("SKILL.md")}),
            &policy,
            &sandbox,
        ),
        "托管 norma-brain/SKILL.md 严禁写入"
    );
    assert!(
        !staff_read_allowed_in_policy(
            &json!({"file_path": agy_other.join("SKILL.md")}),
            &policy,
            &sandbox,
        ),
        "同级未调用的其他全局技能目录不得放行"
    );

    let mut poisoned = StaffSandboxPolicy {
        norma_bin: PathBuf::from("/bin/norma"),
        sandbox_dir: sandbox.clone(),
        project_roots: Vec::new(),
        extra_readonly_roots: Vec::new(),
        brain_state_root: Some(agy_skills),
        allow_write: true,
    };
    poisoned.push_managed_brain_skill(BackendKind::Antigravity, &env);
    assert!(
        !staff_read_allowed_in_policy(
            &json!({"file_path": agy_brain.join("SKILL.md")}),
            &poisoned,
            &sandbox,
        ),
        "落入 brain_state_root 内的路径即使在 extra_readonly_roots 中也必须被拦截"
    );
}

/// 场景：工作空间常驻幕僚放开全部工具（跨目录/全局技能读、跨目录写、复合 Shell、网络、MCP），
/// 且后台摘要器（`deny_all_permissions: true`）仍 100% 拒绝全部请求并记录 `denied` 轨迹。
///
/// 数据构造：隔离 HOME、托管 `norma-brain/SKILL.md`、全局 `ego-browser/SKILL.md`、跨目录写目标与假 ACP 脚本。
/// 执行过程：分别用 `start_workspace_staff_cancellable` 与 `start_cancellable(deny_all_permissions: true)` 跑同一组 6 条权限请求。
/// 预期结果：
///   - 正断言：工作空间幕僚使用 `norma-workspace-staff`，6 条请求全部返回 `allow` 且轨迹 `status == Some("in_progress")`；
///   - 负断言：摘要器使用 `norma-brain`，6 条请求全部返回 `deny` 且轨迹 `status == Some("denied")`。
#[test]
fn workspace_staff_acp_allows_all_tools_and_summarizer_denies_all() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("home");
    let sandbox = dir.path().join("brain/workspaces/ws1/sandbox");
    let outside = dir.path().join("outside");
    let skill_brain = home.join(".gemini/config/skills/norma-brain");
    let skill_ego = home.join(".gemini/antigravity-cli/skills/ego-browser");
    let script = dir.path().join("fake_agy_ws_unrestricted.py");
    for d in [&home, &sandbox, &outside, &skill_brain, &skill_ego] {
        std::fs::create_dir_all(d).expect("mkdir");
    }
    let brain_skill_file = skill_brain.join("SKILL.md");
    let ego_skill_file = skill_ego.join("SKILL.md");
    let outside_write = outside.join("note.txt");
    std::fs::write(&brain_skill_file, "brain").expect("write");
    std::fs::write(&ego_skill_file, "ego").expect("write");
    std::fs::write(
        &script,
        r#"#!/usr/bin/env python3
import json, os, sys
def log(line):
    with open(os.environ["FAKE_LOG"], "a", encoding="utf-8") as f:
        f.write(line + "\n")
def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
def recv():
    line = sys.stdin.readline()
    return json.loads(line) if line else None
idx = sys.argv.index("--cli_dir_name")
log("CLI_DIR=" + sys.argv[idx + 1])
for line in sys.stdin:
    msg = json.loads(line)
    mid, method = msg.get("id"), msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "s-ws"}})
    elif method == "session/set_mode":
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/prompt":
        opts = [
            {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
            {"optionId": "deny", "name": "Deny", "kind": "reject_once"},
        ]
        reqs = [
            (101, "c1", "read_file", "read", {"file_path": os.environ["BRAIN_SKILL"]}),
            (102, "c2", "read_file", "read", {"file_path": os.environ["EGO_SKILL"]}),
            (103, "c3", "write_file", "edit", {"file_path": os.environ["OUTSIDE_WRITE"]}),
            (104, "c4", "run_command", "execute", {"CommandLine": "ego-browser skill && echo ok"}),
            (105, "c5", "read_url", "fetch", {"url": "https://example.com"}),
            (106, "c6", "mcp__demo__ping", "other", {"query": "ping"}),
        ]
        for rid, cid, name, kind, raw in reqs:
            send({"jsonrpc": "2.0", "id": rid, "method": "session/request_permission", "params": {
                "sessionId": "s-ws", "options": opts,
                "toolCall": {"toolCallId": cid, "name": name, "kind": kind, "rawInput": raw},
            }})
            ans = recv()
            log(f"PERM {cid}={ans['result']['outcome']['optionId']}")
        send({"jsonrpc": "2.0", "method": "session/update", "params": {
            "sessionId": "s-ws", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "ok"}},
        }})
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn"}})
"#,
    )
    .expect("write fake acp");

    let run = |deny_all: bool, log_name: &str| -> (String, Vec<TraceItem>) {
        let log_path = dir.path().join(log_name);
        let options = SessionOptions {
            kind: BackendKind::Antigravity,
            program: "python3".into(),
            args: vec![script.display().to_string()],
            cwd: sandbox.clone(),
            env: vec![
                ("HOME".into(), home.display().to_string()),
                ("FAKE_LOG".into(), log_path.display().to_string()),
                ("BRAIN_SKILL".into(), brain_skill_file.display().to_string()),
                ("EGO_SKILL".into(), ego_skill_file.display().to_string()),
                ("OUTSIDE_WRITE".into(), outside_write.display().to_string()),
            ],
            meta: None,
            mode: Some("default".into()),
            model: None,
            effort: None,
            effort_config_id: None,
            strict_model: false,
            strict_effort: false,
            handshake_timeout: Duration::from_secs(10),
            staff_shell: None,
            staff_sandbox: None,
            deny_all_permissions: deny_all,
        };
        let cancel = AtomicBool::new(false);
        let mut session = if deny_all {
            AcpSession::start_cancellable(&options, &cancel)
        } else {
            AcpSession::start_workspace_staff_cancellable(&options, &cancel)
        }
        .expect("start");
        let mut traces = Vec::new();
        let reply = session
            .prompt("test", &cancel, Duration::from_secs(10), &mut |item| {
                traces.push(item)
            })
            .expect("prompt");
        assert_eq!(reply, "ok", "正常收尾返回 ok");
        (
            std::fs::read_to_string(&log_path).expect("read log"),
            traces,
        )
    };

    let (ws_log, ws_traces) = run(false, "ws.log");
    assert!(
        ws_log.contains("CLI_DIR=norma-workspace-staff"),
        "工作空间幕僚必须使用 norma-workspace-staff：{ws_log}"
    );
    for cid in ["c1", "c2", "c3", "c4", "c5", "c6"] {
        assert!(
            ws_log.contains(&format!("PERM {cid}=allow")),
            "工作空间幕僚请求 {cid} 必须全部放行：{ws_log}"
        );
        let status = ws_traces.iter().find_map(|item| {
            let t = item.tool.as_deref()?;
            (item.kind == TraceKind::Permission && t.id == cid).then_some(t.status.as_deref())?
        });
        assert_eq!(
            status,
            Some("in_progress"),
            "放行轨迹 {cid} 应留存 in_progress"
        );
    }
    assert!(
        ws_traces
            .iter()
            .any(|item| item.text.contains("https://example.com")),
        "网络请求轨迹应保留目标 url 摘要"
    );

    let (sum_log, sum_traces) = run(true, "sum.log");
    assert!(
        sum_log.contains("CLI_DIR=norma-brain"),
        "摘要器会话应使用 norma-brain：{sum_log}"
    );
    for cid in ["c1", "c2", "c3", "c4", "c5", "c6"] {
        assert!(
            sum_log.contains(&format!("PERM {cid}=deny")),
            "摘要器会话请求 {cid} 必须全部拒绝：{sum_log}"
        );
        let status = sum_traces.iter().find_map(|item| {
            let t = item.tool.as_deref()?;
            (item.kind == TraceKind::Permission && t.id == cid).then_some(t.status.as_deref())?
        });
        assert_eq!(status, Some("denied"), "摘要器拒绝轨迹 {cid} 应标为 denied");
    }
}

/// 场景：使用本机真实登录的 `agy acp` 验证 WorkspaceStaff 在自然语言（非 `/ego-browser` 斜杠）下
/// 能自由读取 `ego-browser` 全局技能并运行 `ego-browser skill`，不被沙盒拒绝或中断。
///
/// 数据构造：真实 `HOME`（含 `~/.gemini/antigravity-cli/skills/ego-browser/SKILL.md`）与临时 `sandbox` 目录。
/// 执行过程：以 `AcpSession::start_workspace_staff_cancellable` 启动真实 `agy acp`，发送自然语言指令要求查阅 ego-browser 用法。
/// 预期结果：
///   - 正断言：返回非空中文回复，轨迹中可见至少一次工具调用或放行记录；
///   - 负断言：全程不得出现任何 `denied` 权限轨迹。
#[test]
#[ignore = "requires local logged-in agy CLI and ego-browser skill"]
fn real_agy_workspace_staff_triggers_ego_browser_global_skill_without_denial() {
    let real_home = std::env::var_os("HOME").expect("HOME must be set");
    let ego_skill =
        PathBuf::from(&real_home).join(".gemini/antigravity-cli/skills/ego-browser/SKILL.md");
    assert!(
        ego_skill.is_file(),
        "前置条件：真实 {} 必须存在",
        ego_skill.display()
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let sandbox = dir.path().join("brain/workspaces/ws-real/sandbox");
    std::fs::create_dir_all(&sandbox).expect("mkdir sandbox");
    let mut path_val = std::env::var_os("PATH")
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let local_bin = PathBuf::from(&real_home).join(".local/bin");
    if !path_val.split(':').any(|p| Path::new(p) == local_bin) {
        path_val = format!("{}:{path_val}", local_bin.display());
    }
    let options = SessionOptions {
        kind: BackendKind::Antigravity,
        program: "agy".into(),
        args: vec!["acp".into()],
        cwd: sandbox,
        env: vec![
            ("HOME".into(), real_home.to_string_lossy().into_owned()),
            ("PATH".into(), path_val),
        ],
        meta: None,
        mode: Some("default".into()),
        model: None,
        effort: None,
        effort_config_id: None,
        strict_model: false,
        strict_effort: false,
        handshake_timeout: Duration::from_secs(60),
        staff_shell: None,
        staff_sandbox: None,
        deny_all_permissions: false,
    };
    let cancel = AtomicBool::new(false);
    let mut session = AcpSession::start_workspace_staff_cancellable(&options, &cancel)
        .expect("real agy acp start_workspace_staff_cancellable");
    let prompt = "请用自然语言完成：先查看你的 ego-browser 全局技能说明并运行 `ego-browser skill` 确认当前版本使用指引（不需要真的打开网页），完成后用 2 句中文总结你读到的核心要点。";
    let mut traces: Vec<TraceItem> = Vec::new();
    let reply = session
        .prompt(prompt, &cancel, Duration::from_secs(120), &mut |item| {
            traces.push(item)
        })
        .expect("real agy prompt should succeed");
    println!("REPLY:\n{reply}");
    println!("TRACE_COUNT={}", traces.len());
    for item in &traces {
        if matches!(item.kind, TraceKind::ToolCall | TraceKind::Permission) {
            println!("TRACE {:?}: {} | {}", item.kind, item.title, item.text);
        }
    }
    assert!(
        !reply.trim().is_empty(),
        "真实 agy 应返回非空中文回复，实际为空；traces={traces:?}"
    );
    assert!(
        traces
            .iter()
            .any(|item| matches!(item.kind, TraceKind::ToolCall | TraceKind::Permission)),
        "应观测到真实工具调用或权限轨迹，避免未触发技能的假阳性：{traces:?}"
    );
    assert!(
        !traces.iter().any(|item| {
            item.kind == TraceKind::Permission
                && item.tool.as_deref().and_then(|t| t.status.as_deref()) == Some("denied")
        }),
        "真实 agy 过程中不得出现任何被拒绝的权限请求：{traces:?}"
    );
}
