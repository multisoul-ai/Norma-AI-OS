//! 端到端校验 `permission::answer` + `WorkerPermissionPolicy` + `PermissionHost` 协作行为。

use super::{answer, PermissionCtx};
use crate::acp::wire::{Incoming, Rpc};
use crate::acp::worker_hosts::{PermissionHost, WorkerPermissionPolicy, WorkerPermissionReply};
use crate::backend::BackendKind;
use serde_json::{json, Value};
use std::io;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

#[path = "worker_autonomy_tests.rs"]
mod worker_autonomy_tests;

#[derive(Default)]
struct CaptureRpc {
    responses: Vec<(Value, Value)>,
}

impl Rpc for CaptureRpc {
    fn send_request(&mut self, _: &str, _: Value) -> io::Result<u64> {
        Ok(1)
    }

    fn respond(&mut self, id: &Value, result: Value) -> io::Result<()> {
        self.responses.push((id.clone(), result));
        Ok(())
    }

    fn respond_error(&mut self, _: &Value, _: i64, _: &str) -> io::Result<()> {
        Ok(())
    }

    fn recv(&mut self, _: Duration) -> Result<Incoming, mpsc::RecvTimeoutError> {
        Err(mpsc::RecvTimeoutError::Timeout)
    }
}

/// 临时项目内重放两次搜索和 OpenUI 的真实测试命令，三次均应直接返回单次允许。
/// 只有越界搜索和强推应进入审批，记录完整原因并将模拟拒绝原路传回。
#[test]
fn worker_permission_answer_auto_allows_safe_search_and_hosts_real_blocks() {
    let base = tempfile::tempdir().expect("tempdir");
    let repo_a = base.path().join("repo-a");
    let outside = base.path().join("outside");
    std::fs::create_dir_all(repo_a.join("src")).expect("mkdir src");
    std::fs::create_dir_all(&outside).expect("mkdir outside");

    let seen_prompts: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_clone = seen_prompts.clone();
    let mut host = PermissionHost::new(
        "map-perm-e2e",
        Arc::new(move |req| {
            seen_clone
                .lock()
                .expect("lock")
                .push((req.summary.clone(), req.reason.clone()));
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(WorkerPermissionReply { allowed: false });
            rx
        }),
    );
    let policy = WorkerPermissionPolicy {
        scope: Default::default(),
        norma_bin: PathBuf::from("/usr/local/bin/norma"),
        project_roots: vec![repo_a.clone()],
        brain_state_root: None,
    };
    let options = json!([
        {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
        {"optionId": "deny", "name": "Deny", "kind": "reject_once"}
    ]);
    let mut rpc = CaptureRpc::default();
    let outside_cmd = format!("rg '/acode/v[0-9]' {}", outside.display());
    let test = r#"export PATH="$HOME/.cargo/bin:$PATH"; (cargo test --locked -p app --lib openui --config 'profile.test.package.app.opt-level=0') >target/tests.log 2>&1; status_code=$?; tail -40 target/tests.log; exit $status_code"#;
    let calls = [
        (
            1,
            json!({"name": "Bash", "kind": "execute", "rawInput": {"command": "rg '/acode/v[0-9]' ."}}),
        ),
        (
            2,
            json!({"name": "exec_command", "kind": "execute", "rawInput": {"command": {"normaShellCommand": "/bin/zsh -lc \"echo start\\nrg -n '/acode/v[0-9]' src\""}}}),
        ),
        // 先验证独立构建。并发拒绝优先的路径由下方专门的竞态用例覆盖。
        (
            5,
            json!({"kind":"execute","rawInput":{"command":["/bin/zsh","-lc",test]}}),
        ),
        (
            3,
            json!({"name": "Bash", "kind": "execute", "rawInput": {"command": outside_cmd}}),
        ),
        (
            4,
            json!({"name": "Bash", "kind": "execute", "rawInput": {"command": "git push --force origin dev"}}),
        ),
    ];
    for (id, call) in calls {
        answer(
            &mut rpc,
            &json!(id),
            "session/request_permission",
            &json!({"options": options, "toolCall": call}),
            PermissionCtx {
                cancel: &std::sync::atomic::AtomicBool::new(false),
                staff: None,
                worker: Some(&policy),
                permission_host: Some(&mut host),
                questions: None,
                stop: &mut None,
                cwd: &repo_a,
                deny_all: false,
                backend: BackendKind::Antigravity,
                brain_skill_dir: None,
            },
            &mut |_| {},
        )
        .expect("answer succeeds");
    }
    host.poll(&mut rpc, false).expect("poll host");

    for (id, expected, msg) in [
        (1, "allow", "项目内 rg 搜索 /acode/v[0-9] 必须自动放行"),
        (2, "allow", "Codex 嵌套多行检索必须自动放行"),
        (3, "deny", "外部目录搜索经用户拒绝后必须回传 deny"),
        (4, "deny", "高危 git push --force 经用户拒绝后必须回传 deny"),
        (
            5,
            "allow",
            "项目内构建、记录日志和传递退出码不应打断 Worker",
        ),
    ] {
        let (_, res) = rpc
            .responses
            .iter()
            .find(|(rid, _)| rid == &json!(id))
            .expect("response exists");
        assert_eq!(res["outcome"]["optionId"], expected, "{msg}");
    }
    let prompts = seen_prompts.lock().expect("lock");
    assert_eq!(
        prompts.len(),
        2,
        "合法命令不得触发 PermissionHost，仅 2 条越界/高危请求应进入审批"
    );
    assert!(
        prompts[0].0.contains(&outside_cmd) && !prompts[0].1.is_empty(),
        "越界搜索审批卡必须带完整命令摘要与原因"
    );
    assert!(
        prompts[1].0.contains("git push --force") && !prompts[1].1.is_empty(),
        "高危命令审批卡必须带完整命令摘要与原因"
    );
}

/// 重放两次同一授权删除，以及两次已拒绝的越界请求。只允许一次，引擎只提供永久权限时取消。
#[test]
fn worker_limits_one_shot_and_refused_calls() {
    let dir = tempfile::tempdir().expect("project");
    let mut rpc = CaptureRpc::default();
    let mut host = PermissionHost::new(
        "m1",
        Arc::new(|_| {
            let (tx, rx) = mpsc::channel();
            tx.send(WorkerPermissionReply { allowed: false })
                .expect("拒绝");
            rx
        }),
    );
    let policy = WorkerPermissionPolicy {
        scope: crate::acp::worker_scope::WorkerScope::confirmed("m1", "删除文件 old.txt"),
        norma_bin: PathBuf::from("/usr/local/bin/norma"),
        project_roots: vec![dir.path().to_owned()],
        brain_state_root: None,
    };
    for (id, cmd) in [
        (1, "rm old.txt"),
        (2, "rm -- old.txt"),
        (3, "cat ../private"),
        (4, "/bin/zsh -lc 'cat ../private'"),
        (5, "rg ok ."),
    ] {
        let opts = if id == 5 {
            json!([{"optionId":"always","kind":"allow_always"}])
        } else {
            json!([{"optionId":"allow","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}])
        };
        answer(&mut rpc,&json!(id),"session/request_permission",&json!({"options":opts,"toolCall":{"name":"Bash","kind":"execute","rawInput":{"command":cmd}}}),PermissionCtx{cancel:&std::sync::atomic::AtomicBool::new(false),
            staff:None,worker:Some(&policy),permission_host:Some(&mut host),questions:None,stop:&mut None,cwd:dir.path(),deny_all:false,backend:BackendKind::ClaudeCode,brain_skill_dir:None,
        },&mut |_|{}).expect("成功回传");
        assert_eq!(host.waiting(), id == 3, "只有首次越界需要用户，id={id}");
        host.poll(&mut rpc, false).expect("poll");
    }
    assert_eq!(rpc.responses.len(), 5, "每条请求恰好响应一次");
    for (id, result) in rpc.responses {
        let choice = &result["outcome"]["optionId"];
        assert_eq!(choice == "allow", id == 1, "仅首次删除应放行，id={id}");
        assert_ne!(choice, "always", "不得升级永久授权");
    }
}

/// 模拟新检索已进入自动许可处理，在写出之前另一条人工请求收到拒绝。
/// 检查真实 RPC 记录，两条请求都不能得到允许，拒绝原因须送回主循环。
#[test]
fn worker_permission_decline_during_automatic_grant_wins() {
    let dir = tempfile::tempdir().unwrap();
    let policy = WorkerPermissionPolicy {
        scope: Default::default(),
        norma_bin: "norma".into(),
        project_roots: vec![dir.path().into()],
        brain_state_root: None,
    };
    let (tx, rx) = mpsc::channel();
    let mut host = PermissionHost::new(
        "map",
        Arc::new(move |_| {
            let (send, recv) = mpsc::channel();
            tx.send(send).unwrap();
            recv
        }),
    );
    let opts =
        json!([{"kind":"allow_once","optionId":"yes"},{"kind":"reject_once","optionId":"no"}]);
    assert!(
        host.open(
            &json!(1),
            &json!({"options":opts}),
            "read",
            "outside",
            "outside"
        ),
        "先挂起原请求"
    );
    let decline = rx.recv().unwrap();
    let mut rpc = CaptureRpc::default();
    let mut stop = None;
    answer(&mut rpc,&json!(2),"session/request_permission",
        &json!({"options":opts,"toolCall":{"name":"Bash","kind":"execute","rawInput":{"command":"rg test ."}}}),
        PermissionCtx{cancel:&std::sync::atomic::AtomicBool::new(false),staff:None,worker:Some(&policy),permission_host:Some(&mut host),questions:None,stop:&mut stop,cwd:dir.path(),deny_all:false,backend:BackendKind::ClaudeCode,brain_skill_dir:None},
        &mut |_|decline.send(WorkerPermissionReply{allowed:false}).unwrap()).unwrap();
    assert_eq!(
        stop,
        Some("staff.map_worker.request_declined"),
        "保留原拒绝原因"
    );
    assert_eq!(rpc.responses.len(), 2, "两个请求均应关闭");
    assert!(
        rpc.responses
            .iter()
            .all(|(_, r)| r["outcome"]["optionId"] != "yes"),
        "禁止在拒绝后发送自动允许"
    );
}

/// 场景：幕僚拒绝越界读取时轨迹状态必须是 `denied`（而非误标的 `in_progress`），
/// MapWorker 在传入 `brain_skill_dir` 后可只读 `norma-brain/SKILL.md` 但不得写入或读同级其他技能。
///
/// 数据构造：项目目录 `proj`、`skills/norma-brain/SKILL.md`、`skills/other/SKILL.md` 与 `StaffSandboxPolicy`/`WorkerPermissionPolicy`。
/// 执行过程：对 Staff 依次触发越界 read_file 与项目内 read_file；对 MapWorker 依次触发读 `norma-brain/SKILL.md`、写该文件及读 `other/SKILL.md`。
/// 预期结果：
///   - 正断言：Staff 放行项目内读时轨迹 `status == "in_progress"`，MapWorker 读 `norma-brain/SKILL.md` 自动返回 `allow` 且不弹窗；
///   - 负断言：Staff 拒绝越界读时轨迹 `status == "denied"` 且返回 `deny`；MapWorker 写 `norma-brain` 或读 `other` 进入审批弹窗并被拒绝。
#[test]
fn staff_permission_denial_emits_denied_status_and_worker_allows_managed_brain_skill_readonly() {
    use crate::acp::staff_shell::StaffSandboxPolicy;
    use crate::acp::trace::TraceItem;

    let base = tempfile::tempdir().expect("tempdir");
    let proj = base.path().join("proj");
    let skills = base.path().join("skills");
    let brain_skill = skills.join("norma-brain");
    let other_skill = skills.join("other");
    for dir in [&proj, &brain_skill, &other_skill] {
        std::fs::create_dir_all(dir).expect("mkdir");
    }
    std::fs::write(proj.join("README.md"), "ok").expect("write");
    std::fs::write(brain_skill.join("SKILL.md"), "brain").expect("write");
    std::fs::write(other_skill.join("SKILL.md"), "other").expect("write");

    let staff_policy = StaffSandboxPolicy {
        norma_bin: PathBuf::from("/usr/local/bin/norma"),
        sandbox_dir: proj.clone(),
        project_roots: vec![proj.clone()],
        extra_readonly_roots: Vec::new(),
        brain_state_root: None,
        allow_write: false,
    };
    let options = json!([
        {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
        {"optionId": "deny", "name": "Deny", "kind": "reject_once"}
    ]);
    let mut staff_rpc = CaptureRpc::default();
    let mut staff_traces: Vec<TraceItem> = Vec::new();

    answer(
        &mut staff_rpc,
        &json!(1),
        "session/request_permission",
        &json!({
            "options": options,
            "toolCall": {
                "toolCallId": "call-deny",
                "name": "read_file",
                "kind": "read",
                "rawInput": {"file_path": other_skill.join("SKILL.md")}
            }
        }),
        PermissionCtx {
            cancel: &std::sync::atomic::AtomicBool::new(false),
            staff: Some(&staff_policy),
            worker: None,
            permission_host: None,
            questions: None,
            stop: &mut None,
            cwd: &proj,
            deny_all: false,
            backend: BackendKind::Antigravity,
            brain_skill_dir: None,
        },
        &mut |item| staff_traces.push(item),
    )
    .expect("staff deny answer");

    answer(
        &mut staff_rpc,
        &json!(2),
        "session/request_permission",
        &json!({
            "options": options,
            "toolCall": {
                "toolCallId": "call-allow",
                "name": "read_file",
                "kind": "read",
                "rawInput": {"file_path": proj.join("README.md")}
            }
        }),
        PermissionCtx {
            cancel: &std::sync::atomic::AtomicBool::new(false),
            staff: Some(&staff_policy),
            worker: None,
            permission_host: None,
            questions: None,
            stop: &mut None,
            cwd: &proj,
            deny_all: false,
            backend: BackendKind::Antigravity,
            brain_skill_dir: None,
        },
        &mut |item| staff_traces.push(item),
    )
    .expect("staff allow answer");

    assert_eq!(
        staff_rpc.responses[0].1["outcome"]["optionId"], "deny",
        "越界 read_file 必须返回 reject_once"
    );
    assert_eq!(
        staff_traces[0]
            .tool
            .as_ref()
            .and_then(|t| t.status.as_deref()),
        Some("denied"),
        "被策略拒绝的轨迹状态必须为 denied，而非 in_progress"
    );
    assert_eq!(
        staff_rpc.responses[1].1["outcome"]["optionId"], "allow",
        "项目内合法 read_file 必须放行"
    );
    assert_eq!(
        staff_traces[1]
            .tool
            .as_ref()
            .and_then(|t| t.status.as_deref()),
        Some("in_progress"),
        "放行的轨迹状态应保持 in_progress"
    );

    let prompted = Arc::new(Mutex::new(Vec::new()));
    let prompted_clone = prompted.clone();
    let mut host = PermissionHost::new(
        "map-skill",
        Arc::new(move |req| {
            prompted_clone
                .lock()
                .expect("lock")
                .push(req.summary.clone());
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(WorkerPermissionReply { allowed: false });
            rx
        }),
    );
    let worker_policy = WorkerPermissionPolicy {
        scope: Default::default(),
        norma_bin: PathBuf::from("/usr/local/bin/norma"),
        project_roots: vec![proj.clone()],
        brain_state_root: None,
    };
    let mut worker_rpc = CaptureRpc::default();
    let worker_calls = [
        (
            10,
            json!({
                "toolCallId": "w-read-brain",
                "name": "read_file",
                "kind": "read",
                "rawInput": {"file_path": brain_skill.join("SKILL.md")}
            }),
        ),
        (
            11,
            json!({
                "toolCallId": "w-write-brain",
                "name": "write_file",
                "kind": "edit",
                "rawInput": {"file_path": brain_skill.join("SKILL.md")}
            }),
        ),
        (
            12,
            json!({
                "toolCallId": "w-read-other",
                "name": "read_file",
                "kind": "read",
                "rawInput": {"file_path": other_skill.join("SKILL.md")}
            }),
        ),
    ];
    for (id, call) in worker_calls {
        answer(
            &mut worker_rpc,
            &json!(id),
            "session/request_permission",
            &json!({"options": options, "toolCall": call}),
            PermissionCtx {
                cancel: &std::sync::atomic::AtomicBool::new(false),
                staff: None,
                worker: Some(&worker_policy),
                permission_host: Some(&mut host),
                questions: None,
                stop: &mut None,
                cwd: &proj,
                deny_all: false,
                backend: BackendKind::Antigravity,
                brain_skill_dir: Some(brain_skill.as_path()),
            },
            &mut |_| {},
        )
        .expect("worker answer");
        host.poll(&mut worker_rpc, false).expect("poll");
    }

    let resp = |id: i64| {
        worker_rpc
            .responses
            .iter()
            .find(|(rid, _)| rid == &json!(id))
            .expect("response")
            .1["outcome"]["optionId"]
            .clone()
    };
    assert_eq!(
        resp(10),
        "allow",
        "MapWorker 读取托管 norma-brain/SKILL.md 应自动放行"
    );
    assert_eq!(
        resp(11),
        "deny",
        "MapWorker 写入 norma-brain/SKILL.md 不得自动放行"
    );
    assert_eq!(
        resp(12),
        "deny",
        "MapWorker 读取同级其他全局技能不得自动放行"
    );
    assert_eq!(
        prompted.lock().expect("lock").len(),
        2,
        "仅写 norma-brain 与读 other 应触发人工审批"
    );
}
