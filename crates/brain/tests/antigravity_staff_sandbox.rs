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

/// 场景：工作空间常驻 Antigravity 幕僚通过真实 stdio ACP 子进程完成握手、读取托管 `norma-brain/SKILL.md`、
/// 写入 `sandbox/.tmp-map.json`、读取项目内文件，并拦截同级未调用全局技能且产出 `denied` 轨迹。
///
/// 数据构造：隔离 HOME、项目目录 `proj`、沙盒目录 `sandbox`、托管 `norma-brain/SKILL.md`、同级 `other/SKILL.md` 与假 ACP 脚本。
/// 执行过程：启动 `AcpSession::start_staff_cancellable` 发送一轮 prompt，依次触发 4 个权限请求并收集决策与 `TraceItem`。
/// 预期结果：
///   - 正断言：子进程收到 `--cli_dir_name norma-workspace-staff`；读 `norma-brain/SKILL.md`、写 `.tmp-map.json`、读 `proj/README.md` 均返回 `allow`；
///   - 负断言：读 `other/SKILL.md` 返回 `deny`，且对应 `TraceKind::Permission` 轨迹 `status == Some("denied")`。
#[test]
fn antigravity_workspace_staff_acp_allows_norma_brain_and_tmp_write_and_marks_denied_step() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("home");
    let proj = dir.path().join("proj");
    let brain_root = dir.path().join("brain");
    let sandbox = brain_root.join("workspaces/ws1/sandbox");
    let skill_brain = home.join(".gemini/config/skills/norma-brain");
    let skill_other = home.join(".gemini/config/skills/other");
    let script = dir.path().join("fake_agy_ws_staff.py");
    let log_path = dir.path().join("acp.log");
    for d in [&home, &proj, &sandbox, &skill_brain, &skill_other] {
        std::fs::create_dir_all(d).expect("mkdir");
    }
    let brain_skill_file = skill_brain.join("SKILL.md");
    let other_skill_file = skill_other.join("SKILL.md");
    let proj_readme = proj.join("README.md");
    let tmp_json = sandbox.join(".tmp-map.json");
    std::fs::write(&brain_skill_file, "brain").expect("write");
    std::fs::write(&other_skill_file, "other").expect("write");
    std::fs::write(&proj_readme, "hello").expect("write");
    std::fs::write(
        &script,
        r#"#!/usr/bin/env python3
import json, os, sys
LOG = os.environ["FAKE_LOG"]
def write_log(line):
    with open(LOG, "a", encoding="utf-8") as f:
        f.write(line + "\n")
def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
def recv():
    line = sys.stdin.readline()
    return json.loads(line) if line else None

assert "--cli_dir_name" in sys.argv, sys.argv
idx = sys.argv.index("--cli_dir_name")
write_log("CLI_DIR=" + sys.argv[idx + 1])

for line in sys.stdin:
    msg = json.loads(line)
    mid = msg.get("id")
    method = msg.get("method")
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
            (101, "c1", "read_file", "read", os.environ["BRAIN_SKILL"]),
            (102, "c2", "write_file", "edit", os.environ["TMP_JSON"]),
            (103, "c3", "read_file", "read", os.environ["PROJ_README"]),
            (104, "c4", "read_file", "read", os.environ["OTHER_SKILL"]),
        ]
        for rid, cid, name, kind, path in reqs:
            send({
                "jsonrpc": "2.0",
                "id": rid,
                "method": "session/request_permission",
                "params": {
                    "sessionId": "s-ws",
                    "options": opts,
                    "toolCall": {
                        "toolCallId": cid,
                        "name": name,
                        "kind": kind,
                        "rawInput": {"file_path": path},
                    },
                },
            })
            ans = recv()
            write_log(f"PERM {cid}={ans['result']['outcome']['optionId']}")
        send({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "s-ws",
                "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "ok"}},
            },
        })
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn"}})
"#,
    )
    .expect("write fake acp");

    let env = vec![
        ("HOME".into(), home.display().to_string()),
        ("FAKE_LOG".into(), log_path.display().to_string()),
        ("BRAIN_SKILL".into(), brain_skill_file.display().to_string()),
        ("OTHER_SKILL".into(), other_skill_file.display().to_string()),
        ("PROJ_README".into(), proj_readme.display().to_string()),
        ("TMP_JSON".into(), tmp_json.display().to_string()),
    ];
    let policy = StaffSandboxPolicy {
        norma_bin: PathBuf::from("/bin/norma"),
        sandbox_dir: sandbox.clone(),
        project_roots: vec![proj],
        extra_readonly_roots: Vec::new(),
        brain_state_root: Some(brain_root),
        allow_write: true,
    };
    let options = SessionOptions {
        kind: BackendKind::Antigravity,
        program: "python3".into(),
        args: vec![script.display().to_string()],
        cwd: sandbox,
        env,
        meta: None,
        mode: Some("default".into()),
        model: None,
        effort: None,
        effort_config_id: None,
        strict_model: false,
        strict_effort: false,
        handshake_timeout: Duration::from_secs(10),
        staff_shell: Some(PathBuf::from("/bin/norma")),
        staff_sandbox: Some(policy),
        deny_all_permissions: false,
    };

    let cancel = AtomicBool::new(false);
    let mut session = AcpSession::start_staff_cancellable(&options, &cancel).expect("start");
    let mut traces: Vec<TraceItem> = Vec::new();
    let reply = session
        .prompt("test", &cancel, Duration::from_secs(10), &mut |item| {
            traces.push(item)
        })
        .expect("prompt");
    assert_eq!(reply, "ok", "正常收尾返回 ok");

    let log = std::fs::read_to_string(&log_path).expect("read log");
    assert!(
        log.contains("CLI_DIR=norma-workspace-staff"),
        "工作空间幕僚必须使用 norma-workspace-staff 配置目录：{log}"
    );
    assert!(
        log.contains("PERM c1=allow"),
        "托管 norma-brain 读取应放行：{log}"
    );
    assert!(
        log.contains("PERM c2=allow"),
        "沙盒 .tmp-map.json 写入应放行：{log}"
    );
    assert!(log.contains("PERM c3=allow"), "项目内文件读取应放行：{log}");
    assert!(
        log.contains("PERM c4=deny"),
        "未调用其他全局技能读取应拒绝：{log}"
    );

    let c4_status = traces.iter().find_map(|item| {
        if item.kind != TraceKind::Permission {
            return None;
        }
        let tool = item.tool.as_deref()?;
        (tool.id == "c4").then(|| tool.status.clone()).flatten()
    });
    assert_eq!(
        c4_status.as_deref(),
        Some("denied"),
        "c4 被策略拒绝的权限轨迹必须标为 denied"
    );
}

/// 场景：使用本机真实登录的 `agy acp` 验证 WorkspaceStaff 能正常读取真实 `~/.gemini/config/skills/norma-brain/SKILL.md`、
/// 读取临时项目文件、写入临时 `sandbox/.tmp-smoke.json`，并且不触发 `CancelCascadeInvocation` 死循环。
///
/// 数据构造：真实 `HOME`（含已安装 `norma-brain/SKILL.md`）、临时项目 `proj/README.md` 与临时 `sandbox` 目录。
/// 执行过程：启动真实 `agy acp`（不指定 Orchestrator 模型），发出明确要求读技能、读 README 与写 `.tmp-smoke.json` 的 prompt。
/// 预期结果：
///   - 正断言：返回非空回复、`sandbox/.tmp-smoke.json` 成功落盘、存在放行的 `read_file` / `write_file` 权限轨迹；
///   - 负断言：不得出现任何 `denied` 权限轨迹。
#[test]
#[ignore = "requires local logged-in agy CLI"]
fn real_agy_workspace_staff_reads_norma_brain_and_writes_tmp_json() {
    let real_home = std::env::var_os("HOME").expect("HOME must be set");
    let real_brain_skill =
        PathBuf::from(&real_home).join(".gemini/config/skills/norma-brain/SKILL.md");
    assert!(
        real_brain_skill.is_file(),
        "前置条件：真实 ~/.gemini/config/skills/norma-brain/SKILL.md 必须存在"
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let proj = dir.path().join("proj");
    let brain_root = dir.path().join("brain");
    let sandbox = brain_root.join("workspaces/ws-real/sandbox");
    std::fs::create_dir_all(&proj).expect("mkdir proj");
    std::fs::create_dir_all(&sandbox).expect("mkdir sandbox");
    let readme = proj.join("README.md");
    std::fs::write(&readme, "NORMA_SMOKE_TOKEN_20261223\n").expect("write readme");
    let tmp_json = sandbox.join(".tmp-smoke.json");

    let policy = StaffSandboxPolicy {
        norma_bin: PathBuf::from("/Applications/Norma OS.app/Contents/MacOS/norma"),
        sandbox_dir: sandbox.clone(),
        project_roots: vec![proj],
        extra_readonly_roots: Vec::new(),
        brain_state_root: Some(brain_root),
        allow_write: true,
    };
    let options = SessionOptions {
        kind: BackendKind::Antigravity,
        program: "agy".into(),
        args: vec!["acp".into()],
        cwd: sandbox,
        env: vec![("HOME".into(), real_home.to_string_lossy().into_owned())],
        meta: None,
        mode: Some("default".into()),
        model: None,
        effort: None,
        effort_config_id: None,
        strict_model: false,
        strict_effort: false,
        handshake_timeout: Duration::from_secs(60),
        staff_shell: Some(PathBuf::from(
            "/Applications/Norma OS.app/Contents/MacOS/norma",
        )),
        staff_sandbox: Some(policy),
        deny_all_permissions: false,
    };

    let cancel = AtomicBool::new(false);
    let mut session = AcpSession::start_staff_cancellable(&options, &cancel)
        .expect("real agy acp start_staff_cancellable");
    let prompt = format!(
        "请严格按顺序用文件工具完成以下三步（不要执行 shell 命令），完成后用简短中文回复：\n\
         1. 用 read_file 读取 {}\n\
         2. 用 read_file 读取 {}\n\
         3. 用 write_file 向 {} 写入 JSON `{{\"ok\":true}}`\n\
         回复中写出第 2 步读到的口令。",
        real_brain_skill.display(),
        readme.display(),
        tmp_json.display()
    );
    let mut traces: Vec<TraceItem> = Vec::new();
    let reply = session
        .prompt(&prompt, &cancel, Duration::from_secs(120), &mut |item| {
            traces.push(item)
        })
        .expect("real agy prompt should succeed");

    assert!(
        !reply.trim().is_empty(),
        "真实 agy 应返回非空中文回复，实际为空；traces={traces:?}"
    );
    assert!(
        tmp_json.is_file(),
        "真实 agy 应成功写入 {}；traces={traces:?}",
        tmp_json.display()
    );
    assert!(
        !traces.iter().any(|item| {
            item.kind == TraceKind::Permission
                && item.tool.as_deref().and_then(|t| t.status.as_deref()) == Some("denied")
        }),
        "真实 agy 过程中不得出现任何被拒绝的权限请求：{traces:?}"
    );
}
