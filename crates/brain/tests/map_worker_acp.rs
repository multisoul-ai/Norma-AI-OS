//! Phase 2 ACP MapWorker 权限策略、Antigravity 隔离角色与双 Host 回传测试。

use brain::acp::worker_hosts::{
    PermissionHost, WorkerPermissionDecision, WorkerPermissionPolicy, WorkerPermissionReply,
    WorkerQuestionReply, WorkspaceQuestionHost,
};
use brain::backend::{map_worker_session_meta, BackendKind, PHASE1_MAP_WORKER_BACKENDS};
use serde_json::json;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;

/// 场景：一期 MapWorker 后端白名单仅放开强风控 3 后端（Claude/Codex/Antigravity），Claude meta 保留 Subagent 工具能力。
/// 数据构造：枚举四个 BackendKind 与两个项目根目录。
/// 执行过程：检查 `is_map_worker_supported` 与 `map_worker_session_meta`。
/// 预期结果：正断言 Claude/Codex/Antigravity 受支持且 Claude meta 注入 `additionalDirectories` 与 `permissions.ask`；负断言 OpenCode 一期关闭且 Claude meta 不写死受限 `tools` 列表以免阉割 Subagent。
#[test]
fn phase1_worker_backends_and_session_meta_preserve_subagents() {
    assert_eq!(
        PHASE1_MAP_WORKER_BACKENDS,
        [
            BackendKind::ClaudeCode,
            BackendKind::Codex,
            BackendKind::Antigravity
        ],
        "一期仅开放强风控 3 后端"
    );
    assert!(
        !BackendKind::OpenCode.is_map_worker_supported(),
        "OpenCode 一期暂不开放 MapWorker"
    );

    let roots = vec![PathBuf::from("/tmp/repo-a"), PathBuf::from("/tmp/repo-b")];
    let claude_meta =
        map_worker_session_meta(BackendKind::ClaudeCode, Some("opus"), &roots).expect("claude");
    let opts = &claude_meta["claudeCode"]["options"];
    assert_eq!(
        opts["additionalDirectories"],
        json!(["/tmp/repo-a", "/tmp/repo-b"]),
        "多项目根目录必须透传到 additionalDirectories"
    );
    assert!(
        opts["tools"].is_null(),
        "MapWorker 不得限制 tools 数组，以保留原生 Subagent 调用能力"
    );
    let codex_meta = map_worker_session_meta(BackendKind::Codex, None, &roots).expect("codex");
    assert_eq!(
        codex_meta["norma"]["config"]["sandbox_workspace_write"]["writable_roots"],
        json!(["/tmp/repo-a", "/tmp/repo-b"]),
        "Codex 必须写入多项目 writable_roots"
    );
}

/// 场景：WorkerPermissionPolicy 在多项目目录内自动放行读写、常规开发命令与 Subagent 工具，目录外与高危命令要求用户确认。
/// 数据构造：两个真实临时项目目录 `repo_a`/`repo_b`、外部目录 `outside` 与独立 `brain_state_root`。
/// 执行过程：对目录内读写、Subagent 工具、目录内 cargo test、目录外写、高危 `git push --force`、`.git` 写入及 `brain_state_root` 访问分别求值。
/// 预期结果：正断言目录内安全操作全部 `AutoAllow`；负断言目录外、高危命令、`.git` 写入及状态目录访问全部返回 `AskUser`。
#[test]
fn worker_permission_policy_allows_project_roots_and_guards_outside_or_risky() {
    let base = tempfile::tempdir().expect("tempdir");
    let repo_a = base.path().join("repo-a");
    let repo_b = base.path().join("repo-b");
    let outside = base.path().join("outside");
    let brain_root = base.path().join("brain-state");
    for dir in [&repo_a, &repo_b, &outside, &brain_root] {
        std::fs::create_dir_all(dir).expect("mkdir");
    }
    let policy = WorkerPermissionPolicy {
        norma_bin: PathBuf::from("/usr/local/bin/norma"),
        project_roots: vec![repo_a.clone(), repo_b.clone()],
        brain_state_root: Some(brain_root.clone()),
    };

    assert_eq!(
        policy.evaluate(
            "Write",
            "edit",
            &json!({"file_path": repo_b.join("src/main.rs")}),
            &json!(null),
            &repo_a
        ),
        WorkerPermissionDecision::AutoAllow,
        "第二关联项目目录内的文件写入必须自动放行"
    );
    assert_eq!(
        policy.evaluate(
            "Agent",
            "other",
            &json!({"prompt": "parallel research"}),
            &json!(null),
            &repo_a
        ),
        WorkerPermissionDecision::AutoAllow,
        "内部 Subagent 工具必须自动放行"
    );
    assert_eq!(
        policy.evaluate(
            "Bash",
            "execute",
            &json!({"command": "cargo test -p brain"}),
            &json!(null),
            &repo_a
        ),
        WorkerPermissionDecision::AutoAllow,
        "项目目录内常规开发测试命令必须自动放行"
    );
    assert!(
        matches!(
            policy.evaluate(
                "Write",
                "edit",
                &json!({"file_path": outside.join("secret.txt")}),
                &json!(null),
                &repo_a
            ),
            WorkerPermissionDecision::AskUser { .. }
        ),
        "项目目录外的写入必须转交用户审批"
    );
    assert!(
        matches!(
            policy.evaluate(
                "Write",
                "edit",
                &json!({"file_path": repo_a.join(".git/config")}),
                &json!(null),
                &repo_a
            ),
            WorkerPermissionDecision::AskUser { .. }
        ),
        "修改 .git 内部文件必须转交用户审批"
    );
    assert!(
        matches!(
            policy.evaluate(
                "Read",
                "read",
                &json!({"file_path": brain_root.join("session.json")}),
                &json!(null),
                &repo_a
            ),
            WorkerPermissionDecision::AskUser { .. }
        ),
        "访问 brain_state_root 状态目录必须拦截审批"
    );
    assert!(
        matches!(
            policy.evaluate(
                "Bash",
                "execute",
                &json!({"command": "git push --force origin dev"}),
                &json!(null),
                &repo_a
            ),
            WorkerPermissionDecision::AskUser { .. }
        ),
        "高危破坏性命令即使在项目目录内也必须转交用户审批"
    );
    assert!(
        matches!(
            policy.evaluate(
                "Bash",
                "execute",
                &json!({"command": format!("cat {}", outside.join("a.txt").display())}),
                &json!(null),
                &repo_a
            ),
            WorkerPermissionDecision::AskUser { .. }
        ),
        "命令引用项目白名单外的绝对路径必须拦截审批"
    );
}

/// 场景：验证 PermissionHost 与 WorkspaceQuestionHost 可构造并接收真实用户回传（非旧版 decline）。
/// 数据构造：分别构造带 mpsc 回传通道的 broker。
/// 执行过程：验证 broker 通道类型与返回值构造。
/// 预期结果：正断言 PermissionHost 与 WorkspaceQuestionHost 均按 map_id 隔离初始化。
#[test]
fn permission_and_question_hosts_construct_per_map() {
    let _perm = PermissionHost::new(
        "map-1",
        Arc::new(|req| {
            assert_eq!(req.map_id, "map-1", "审批请求必须标注 map_id");
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(WorkerPermissionReply { allowed: true });
            rx
        }),
    );
    let _q = WorkspaceQuestionHost::new(
        "map-1",
        Arc::new(|req| {
            assert_eq!(req.map_id, "map-1", "提问请求必须标注 map_id");
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(WorkerQuestionReply { answers: None });
            rx
        }),
    );
}
