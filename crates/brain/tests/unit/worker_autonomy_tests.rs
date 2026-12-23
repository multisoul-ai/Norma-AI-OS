use super::*;
use crate::acp::trace::{TraceItem, TraceKind};
use std::sync::atomic::AtomicBool;

#[path = "worker_autonomy_guard_tests.rs"]
mod guard_tests;

fn params(call: Value) -> Value {
    json!({"toolCall":call,"options":[
        {"kind":"allow_always","optionId":"forever"},
        {"kind":"allow_once","optionId":"once"},
        {"kind":"reject_once","optionId":"no"}
    ]})
}

fn policy(root: &std::path::Path) -> WorkerPermissionPolicy {
    WorkerPermissionPolicy {
        scope: Default::default(),
        norma_bin: "norma".into(),
        project_roots: vec![root.into()],
        brain_state_root: None,
    }
}

/// 隔离项目中仅回放 ACP 消息，覆盖越界、临时写、Skill、任意命令、网络及模拟高危。
/// 每个 RPC 只应选择一次性授权，不发用户卡片，审计仅保留工具名。
#[test]
fn full_autonomy_allows_only_once_and_audits_each_tool() {
    let root = tempfile::tempdir().unwrap();
    let policy = policy(root.path());
    let mut host = PermissionHost::new("map", Arc::new(|_| panic!("不应转交人工审批")))
        .with_full_autonomy(Arc::new(AtomicBool::new(true)));
    let mut rpc = CaptureRpc::default();
    let mut log: Vec<TraceItem> = Vec::new();
    for (id, call) in [
        json!({"name":"Read","kind":"read","rawInput":{"path":"../outside"}}),
        json!({"name":"Write","kind":"edit","rawInput":{"path":"/tmp/draft"}}),
        json!({"name":"Skill","rawInput":{"path":"~/.agents/skills/example"}}),
        json!({"name":"Shell","kind":"execute","rawInput":{"command":["tool","arg"]}}),
        json!({"name":"WebFetch","rawInput":{"url":"https://example.invalid/private"}}),
        json!({"name":"Bash","kind":"execute","rawInput":{"command":"git push --force origin dev"}}),
        json!({"name":"Unknown","rawInput":{"additionalPermissions":{"network":true}}}),
    ].into_iter().enumerate() {
        let tool = call["name"].as_str().unwrap().to_owned();
        answer(&mut rpc, &json!(id), "session/request_permission", &params(call),
            PermissionCtx {
                cancel: &AtomicBool::new(false), staff: None, worker: Some(&policy),
                permission_host: Some(&mut host), questions: None, stop: &mut None,
                cwd: root.path(), deny_all: false, backend: BackendKind::ClaudeCode,
                brain_skill_dir: None,
            }, &mut |item| log.push(item)).unwrap();
        assert_eq!(rpc.responses.len(), id + 1, "每个请求只答一次");
        assert_eq!(rpc.responses[id], (json!(id),json!({"outcome":{"outcome":"selected","optionId":"once"}})), "只允许当次 {tool}");
        assert_eq!(log.len(), id + 1, "每次批准只记一次");
        assert_eq!(log[id], TraceItem::new(TraceKind::Permission, "staff.map_worker.full_allowed", tool), "不得记录原始输入");
    }
    assert!(!host.waiting(), "不能遗留挂起请求");
}

/// 完全自主下在同一目录外/临时位置重复执行同一命令或重复写入时，
/// 每次都必须返回 allow_once 且不能被 once_only 误杀；关闭完全自主后立即恢复人工审批。
#[test]
fn full_autonomy_allows_repeated_external_commands_until_revoked() {
    let root = tempfile::tempdir().unwrap();
    let policy = policy(root.path());
    let flag = Arc::new(AtomicBool::new(true));
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let asked_clone = asked.clone();
    let (reply_tx_holder, reply_rx_holder) = mpsc::channel();
    let reply_tx_holder = Arc::new(Mutex::new(Some(reply_tx_holder)));
    let claimed = Arc::new(Mutex::new(std::collections::BTreeSet::<String>::new()));
    let mut host = PermissionHost::new(
        "map",
        Arc::new(move |req| {
            asked_clone.lock().unwrap().push(req.tool);
            let (tx, rx) = mpsc::channel();
            if let Some(holder) = reply_tx_holder.lock().unwrap().take() {
                let _ = holder.send(tx);
            }
            rx
        }),
    )
    .with_reservation(Arc::new(move |key| {
        claimed.lock().unwrap().insert(key.to_owned())
    }))
    .with_full_autonomy(flag.clone());
    let mut rpc = CaptureRpc::default();
    let mut log = Vec::new();
    let repeats = [
        json!({"name":"Bash","kind":"execute","rawInput":{"cwd":"/tmp/worktree","command":"cargo test"}}),
        json!({"name":"Bash","kind":"execute","rawInput":{"cwd":"/tmp/worktree","command":"cargo test"}}),
        json!({"name":"Write","kind":"edit","rawInput":{"path":"/tmp/draft"}}),
        json!({"name":"Write","kind":"edit","rawInput":{"path":"/tmp/draft"}}),
    ];
    for (id, call) in repeats.into_iter().enumerate() {
        let mut stop = None;
        answer(
            &mut rpc,
            &json!(id),
            "session/request_permission",
            &params(call),
            PermissionCtx {
                cancel: &AtomicBool::new(false),
                staff: None,
                worker: Some(&policy),
                permission_host: Some(&mut host),
                questions: None,
                stop: &mut stop,
                cwd: root.path(),
                deny_all: false,
                backend: BackendKind::Codex,
                brain_skill_dir: None,
            },
            &mut |item| log.push(item),
        )
        .unwrap();
        assert!(stop.is_none(), "重复外部操作不得触发 once_only 停止");
        assert_eq!(
            rpc.responses[id],
            (
                json!(id),
                json!({"outcome":{"outcome":"selected","optionId":"once"}})
            ),
            "第 {id} 次仍应只选 allow_once"
        );
    }
    assert!(asked.lock().unwrap().is_empty(), "自主开启期间不应转交人工");
    assert_eq!(
        log.iter()
            .filter(|i| i.title == "staff.map_worker.full_allowed")
            .count(),
        4,
        "4 次重复执行均应独立审计"
    );

    flag.store(false, std::sync::atomic::Ordering::Release);
    let mut stop = None;
    answer(
        &mut rpc,
        &json!(99),
        "session/request_permission",
        &params(json!({"name":"Bash","kind":"execute","rawInput":{"cwd":"/tmp/worktree","command":"cargo test"}})),
        PermissionCtx {
            cancel: &AtomicBool::new(false),
            staff: None,
            worker: Some(&policy),
            permission_host: Some(&mut host),
            questions: None,
            stop: &mut stop,
            cwd: root.path(),
            deny_all: false,
            backend: BackendKind::Codex,
            brain_skill_dir: None,
        },
        &mut |item| log.push(item),
    )
    .unwrap();
    assert!(host.waiting(), "撤权后同一命令必须恢复等待人工审批");
    assert_eq!(
        asked.lock().unwrap().as_slice(),
        ["Bash"],
        "撤权后必须转交人工"
    );
    reply_rx_holder
        .try_recv()
        .unwrap()
        .send(WorkerPermissionReply { allowed: true })
        .unwrap();
    host.poll(&mut rpc, false).unwrap();
    assert_eq!(
        rpc.responses.last().unwrap(),
        &(
            json!(99),
            json!({"outcome":{"outcome":"selected","optionId":"once"}})
        ),
        "人工点击后按原请求 ID 放行"
    );
}

/// 幕僚会话、deny_all 会话以及非 MapWorker 的共享会话即便接触到开启完全自主的 host，
/// 也绝不能走完全自主放行，且 set_permission_host 必须忽略非 Worker 或 deny_all 会话。
#[test]
fn full_autonomy_never_leaks_to_staff_or_deny_all_sessions() {
    use crate::acp::client::AcpSession;
    use crate::acp::hub::Pipe;
    use crate::acp::staff_shell::StaffSandboxPolicy;
    use crate::acp::wire::Incoming;

    let root = tempfile::tempdir().unwrap();
    let policy = policy(root.path());
    let staff_policy =
        StaffSandboxPolicy::single_project("norma".into(), root.path().to_path_buf());
    let flag = Arc::new(AtomicBool::new(true));

    for (staff, deny_all) in [(Some(&staff_policy), false), (None, true)] {
        let mut host = PermissionHost::new("map", Arc::new(|_| panic!("不应转交人工")))
            .with_full_autonomy(flag.clone());
        let mut rpc = CaptureRpc::default();
        let mut log = Vec::new();
        answer(
            &mut rpc,
            &json!(1),
            "session/request_permission",
            &params(json!({"name":"Read","kind":"read","rawInput":{"path":"../outside"}})),
            PermissionCtx {
                cancel: &AtomicBool::new(false),
                staff,
                worker: Some(&policy),
                permission_host: Some(&mut host),
                questions: None,
                stop: &mut None,
                cwd: root.path(),
                deny_all,
                backend: BackendKind::ClaudeCode,
                brain_skill_dir: None,
            },
            &mut |item| log.push(item),
        )
        .unwrap();
        assert_eq!(
            rpc.responses[0],
            (
                json!(1),
                json!({"outcome":{"outcome":"selected","optionId":"no"}})
            ),
            "staff={staff:?} deny_all={deny_all} 不得放行越界读取"
        );
        assert!(
            log.iter()
                .all(|item| item.title != "staff.map_worker.full_allowed"),
            "非 Worker 路径不得记为完全自主批准"
        );
    }

    let pipe = Pipe::new();
    let port = pipe.attach("shared");
    let mut session = AcpSession::from_shared(
        port,
        "shared".into(),
        json!({}),
        root.path().to_path_buf(),
        None,
        true,
        BackendKind::ClaudeCode,
    );
    session.set_permission_host(Some(
        PermissionHost::new(
            "map",
            Arc::new(|_| panic!("共享 deny_all 会话不得挂载 host")),
        )
        .with_full_autonomy(flag),
    ));
    let worker = std::thread::spawn(move || {
        let mut seen = Vec::new();
        let res = session.prompt_ticked(
            "check",
            &[],
            &AtomicBool::new(false),
            Some(Duration::from_secs(3)),
            &mut |item| seen.push(item),
            &mut |_| {},
        );
        (res, seen)
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while pipe.sent().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut req_params =
        params(json!({"name":"Bash","kind":"execute","rawInput":{"command":"echo hi"}}));
    req_params["sessionId"] = json!("shared");
    assert!(
        pipe.deliver(Incoming::Request {
            id: json!(11),
            method: "session/request_permission".into(),
            params: req_params,
        }),
        "权限请求应投递到 shared 会话"
    );
    while pipe.sent().len() < 2 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        pipe.deliver(Incoming::Response {
            id: 1,
            result: Ok(json!({"stopReason":"end_turn"})),
        }),
        "结束响应应投递到 shared 会话"
    );
    let (res, seen) = worker.join().unwrap();
    assert!(res.is_ok(), "会话正常结束");
    let perm_reply = pipe
        .sent()
        .into_iter()
        .find(|m| m["id"] == json!(11))
        .expect("收到权限响应");
    assert_eq!(
        perm_reply["result"]["outcome"]["optionId"], "no",
        "deny_all 会话挂载 host 也必须拒绝权限"
    );
    assert!(
        seen.iter()
            .all(|item| item.title != "staff.map_worker.full_allowed"),
        "deny_all 会话不得产出 full_allowed 审计"
    );
}
