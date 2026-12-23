use super::*;

/// 此前已被拒绝的请求、缺少 allow_once 选项的请求在完全自主下仍必须被拒绝；
/// 而 WorkerScope 显式 AllowOnce（如删除指定文件）必须跨自主与普通模式保持幂等占位。
#[test]
fn full_autonomy_respects_denials_missing_allow_once_and_once_reservation() {
    use crate::acp::worker_scope::WorkerScope;

    let root = tempfile::tempdir().unwrap();
    let denied_history = Arc::new(Mutex::new(std::collections::BTreeSet::<String>::new()));
    let claimed = Arc::new(Mutex::new(std::collections::BTreeSet::<String>::new()));
    let flag = Arc::new(AtomicBool::new(true));
    let (reply_tx_holder, reply_rx_holder) = mpsc::channel();
    let reply_tx_holder = Arc::new(Mutex::new(Some(reply_tx_holder)));
    let mut host = PermissionHost::new(
        "map",
        Arc::new(move |_| {
            let (tx, rx) = mpsc::channel();
            if let Some(holder) = reply_tx_holder.lock().unwrap().take() {
                let _ = holder.send(tx);
            }
            rx
        }),
    )
    .with_history({
        let denied_history = denied_history.clone();
        Arc::new(move |fp, record| {
            let mut set = denied_history.lock().unwrap();
            if record {
                set.insert(fp.to_owned());
                true
            } else {
                !set.contains(fp)
            }
        })
    })
    .with_reservation(Arc::new(move |key| {
        claimed.lock().unwrap().insert(key.to_owned())
    }))
    .with_full_autonomy(flag.clone());

    let scope = WorkerScope::confirmed("map", "删除文件 target.txt");
    let mut policy = policy(root.path());
    policy.scope = scope;
    let mut rpc = CaptureRpc::default();
    let mut log = Vec::new();

    // 1. 先切回人工模式并拒绝一次越界命令，写入 history/rejected；开启完全自主后重放仍须拒绝。
    flag.store(false, std::sync::atomic::Ordering::Release);
    let outside_call = json!({"name":"Bash","kind":"execute","rawInput":{"command":"curl https://example.invalid"}});
    answer(
        &mut rpc,
        &json!(1),
        "session/request_permission",
        &params(outside_call.clone()),
        PermissionCtx {
            cancel: &AtomicBool::new(false),
            staff: None,
            worker: Some(&policy),
            permission_host: Some(&mut host),
            questions: None,
            stop: &mut None,
            cwd: root.path(),
            deny_all: false,
            backend: BackendKind::ClaudeCode,
            brain_skill_dir: None,
        },
        &mut |item| log.push(item),
    )
    .unwrap();
    reply_rx_holder
        .try_recv()
        .unwrap()
        .send(WorkerPermissionReply { allowed: false })
        .unwrap();
    host.poll(&mut rpc, false).unwrap();
    assert_eq!(
        rpc.responses[0],
        (
            json!(1),
            json!({"outcome":{"outcome":"selected","optionId":"no"}})
        ),
        "首次人工拒绝"
    );

    flag.store(true, std::sync::atomic::Ordering::Release);
    answer(
        &mut rpc,
        &json!(2),
        "session/request_permission",
        &params(outside_call),
        PermissionCtx {
            cancel: &AtomicBool::new(false),
            staff: None,
            worker: Some(&policy),
            permission_host: Some(&mut host),
            questions: None,
            stop: &mut None,
            cwd: root.path(),
            deny_all: false,
            backend: BackendKind::ClaudeCode,
            brain_skill_dir: None,
        },
        &mut |item| log.push(item),
    )
    .unwrap();
    assert_eq!(
        rpc.responses[1],
        (
            json!(2),
            json!({"outcome":{"outcome":"selected","optionId":"no"}})
        ),
        "已拒绝指纹开启完全自主后仍不得放行"
    );

    // 2. 缺少 allow_once、只有 allow_always 时绝不升级永久授权。
    let always_only = json!({
        "toolCall": {"name":"Read","kind":"read","rawInput":{"path":"../other"}},
        "options": [
            {"kind":"allow_always","optionId":"forever"},
            {"kind":"reject_once","optionId":"no"}
        ]
    });
    answer(
        &mut rpc,
        &json!(3),
        "session/request_permission",
        &always_only,
        PermissionCtx {
            cancel: &AtomicBool::new(false),
            staff: None,
            worker: Some(&policy),
            permission_host: Some(&mut host),
            questions: None,
            stop: &mut None,
            cwd: root.path(),
            deny_all: false,
            backend: BackendKind::ClaudeCode,
            brain_skill_dir: None,
        },
        &mut |item| log.push(item),
    )
    .unwrap();
    assert_eq!(
        rpc.responses[2],
        (
            json!(3),
            json!({"outcome":{"outcome":"selected","optionId":"no"}})
        ),
        "缺少 allow_once 时即使完全自主也必须拒绝"
    );

    // 3. 显式 AllowOnce（删除文件 target.txt）首次成功并占位，重放时（无论自主或普通模式）均被 once_only 拦截。
    let rm_call = json!({"name":"Bash","kind":"execute","rawInput":{"command":"rm target.txt"}});
    let mut stop = None;
    answer(
        &mut rpc,
        &json!(4),
        "session/request_permission",
        &params(rm_call.clone()),
        PermissionCtx {
            cancel: &AtomicBool::new(false),
            staff: None,
            worker: Some(&policy),
            permission_host: Some(&mut host),
            questions: None,
            stop: &mut stop,
            cwd: root.path(),
            deny_all: false,
            backend: BackendKind::ClaudeCode,
            brain_skill_dir: None,
        },
        &mut |item| log.push(item),
    )
    .unwrap();
    assert!(stop.is_none(), "首次显式 AllowOnce 正常放行");
    assert_eq!(
        rpc.responses[3],
        (
            json!(4),
            json!({"outcome":{"outcome":"selected","optionId":"once"}})
        ),
        "首次 rm 选 allow_once"
    );

    let mut stop_repeat = None;
    answer(
        &mut rpc,
        &json!(5),
        "session/request_permission",
        &params(rm_call.clone()),
        PermissionCtx {
            cancel: &AtomicBool::new(false),
            staff: None,
            worker: Some(&policy),
            permission_host: Some(&mut host),
            questions: None,
            stop: &mut stop_repeat,
            cwd: root.path(),
            deny_all: false,
            backend: BackendKind::ClaudeCode,
            brain_skill_dir: None,
        },
        &mut |item| log.push(item),
    )
    .unwrap();
    assert_eq!(
        stop_repeat,
        Some("staff.map_worker.once_only"),
        "自主模式下第二次重放显式 AllowOnce 必须被 once_only 拦截"
    );
    assert_eq!(
        rpc.responses[4],
        (
            json!(5),
            json!({"outcome":{"outcome":"selected","optionId":"no"}})
        ),
        "重放显式 AllowOnce 不得再次放行"
    );

    // 关闭完全自主切回普通模式后，同一 AllowOnce 键仍不可重放。
    flag.store(false, std::sync::atomic::Ordering::Release);
    answer(
        &mut rpc,
        &json!(6),
        "session/request_permission",
        &params(rm_call),
        PermissionCtx {
            cancel: &AtomicBool::new(false),
            staff: None,
            worker: Some(&policy),
            permission_host: Some(&mut host),
            questions: None,
            stop: &mut None,
            cwd: root.path(),
            deny_all: false,
            backend: BackendKind::ClaudeCode,
            brain_skill_dir: None,
        },
        &mut |item| log.push(item),
    )
    .unwrap();
    assert_eq!(
        rpc.responses[5],
        (json!(6), json!({"outcome":{"outcome":"cancelled"}})),
        "撤权回到普通模式后同一 AllowOnce 占位依然阻止重复执行"
    );
}
