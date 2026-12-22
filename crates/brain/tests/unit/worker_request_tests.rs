use super::*;
use crate::acp::hub::Pipe;
use std::sync::mpsc;

/// 一条越界读请求在原会话中等待，模拟截止时仍未收到回复。
/// 只在过期时拒绝一次并按原请求 ID 收回卡片，随后不能再响应旧请求。
#[test]
fn worker_permission_expiry_closes_the_original_request() {
    let pipe = Pipe::new();
    let mut rpc = pipe.attach("worker");
    let (tx, rx) = mpsc::channel();
    let (closed, received) = mpsc::channel();
    let mut host = PermissionHost::new(
        "map",
        Arc::new(move |req| {
            let (answer, reply) = mpsc::channel();
            tx.send((req.request_id, answer)).expect("收到请求");
            reply
        }),
    )
    .on_close(Arc::new(move |id, granted| {
        closed.send((id, granted)).expect("记录过期");
    }));
    let params = json!({"options":[{"kind":"allow_once","optionId":"yes"},{"kind":"reject_once","optionId":"no"}]});
    host.open(&json!(7), &params, "read", "external", "outside");
    let (id, answer) = rx.try_recv().expect("原请求");
    host.poll(&mut rpc, false).expect("等待");
    assert!(
        host.waiting() && pipe.sent().is_empty(),
        "未过期时保留请求，不能替人决定"
    );
    host.poll(&mut rpc, true).expect("截止");
    host.poll(&mut rpc, true).expect("重复检查");
    assert_eq!(
        received.try_recv().expect("回收卡片"),
        (id, false),
        "通知必须带原 ID 且标识未获准"
    );
    assert_eq!(pipe.sent().len(), 1, "同一请求只能响应一次");
    assert_eq!(
        pipe.sent()[0]["result"]["outcome"]["optionId"],
        "no",
        "超时不可放行"
    );
    assert!(
        answer
            .send(WorkerPermissionReply { allowed: true })
            .is_err(),
        "超时后放行不得生效"
    );
}

/// 技术选择由 Worker 自行判断，登录才交给用户。两个表单都回复 decline，
/// 但用户只跳过一次登录，只有这次应通知宿主停止自动续跑并关闭原卡片。
#[test]
fn worker_only_closes_questions_that_were_presented() {
    let pipe = Pipe::new();
    let mut rpc = pipe.attach("worker");
    let (tx, shown) = mpsc::channel();
    let (closed, received) = mpsc::channel();
    let mut host = WorkspaceQuestionHost::new(
        "map",
        Arc::new(move |request| {
            tx.send(request.question_id).expect("问题交给用户");
            let (answer, reply) = mpsc::channel();
            answer
                .send(WorkerQuestionReply { answers: None })
                .expect("跳过");
            reply
        }),
    )
    .on_close(Arc::new(move |id, answered| {
        closed.send((id, answered)).expect("记录关闭");
    }));
    for (id, title) in [(1, "使用哪种测试框架？"), (2, "需要人工，请手动登录")] {
        let params = json!({"mode":"form","toolCallId":"q","requestedSchema":{"properties":{"q1":{"type":"string","title":title}}}});
        assert!(host.open(&json!(id), &params), "解析表单 {id}");
        flush_worker_requests(
            &mut rpc,
            None,
            Some(&mut host),
            &AtomicBool::new(false),
            false,
            &mut |_| {},
        )
        .expect("完成问题");
    }
    let id = shown.try_recv().expect("仅人工登录显示卡片");
    assert!(shown.try_recv().is_err(), "不能索要技术决定");
    assert_eq!(
        received.try_iter().collect::<Vec<_>>(),
        [(id, false)],
        "技术选择不是用户拒绝"
    );
    assert_eq!(pipe.sent().len(), 2, "两个表单都要得到回应");
}

/// 允许先到队列但未发给引擎。清场或第二个请求先拒绝时，两个请求均不得放行。
#[test]
fn worker_request_stop_wins_over_queued_allow() {
    for expire in [true, false] {
        let pipe = Pipe::new();
        let mut rpc = pipe.attach("worker");
        let mut host = PermissionHost::new(
            "map",
            Arc::new(|req| {
                let (tx, rx) = mpsc::channel();
                tx.send(WorkerPermissionReply {
                    allowed: req.summary == "first",
                })
                .expect("enqueue");
                rx
            }),
        );
        for (id, name) in [(1, "first"), (2, "second")] {
            let params = json!({"toolCall":{"rawInput":{"path":name}},"options":[{"kind":"allow_once","optionId":"yes"},{"kind":"reject_once","optionId":"no"}]});
            assert!(
                host.open(&json!(id), &params, "read", name, "outside"),
                "request {id}"
            );
        }
        host.poll(&mut rpc, expire).expect("drain");
        assert_eq!(pipe.sent().len(), 2, "close both pending requests");
        assert!(
            pipe.sent()
                .iter()
                .all(|m| m["result"]["outcome"]["optionId"] == "no"),
            "no queued allow after closing or concurrent refusal"
        );
    }
}

/// 同一张图中再次显式批准项目外检索应可读，删除占位冲突必须单独报告。
/// 令占位函数始终失败，确认只读查询不依赖该占位，写操作没有拿到许可。
#[test]
fn worker_manual_reads_do_not_consume_write_reservations() {
    let pipe = Pipe::new();
    let mut rpc = pipe.attach("worker");
    let mut host = PermissionHost::new(
        "map",
        Arc::new(|_| {
            let (tx, rx) = mpsc::channel();
            tx.send(WorkerPermissionReply { allowed: true }).unwrap();
            rx
        }),
    )
    .with_reservation(Arc::new(|_| false));
    for (id, cmd) in [
        (1, "rg text ../outside"),
        (2, "rg text ../outside"),
        (3, "rm ../outside"),
    ] {
        let params = json!({"toolCall":{"kind":"execute","rawInput":{"command":cmd}},"options":[{"kind":"allow_once","optionId":"yes"}]});
        assert!(
            host.open(&json!(id), &params, "execute", cmd, "outside"),
            "每次都要明确批准"
        );
        let reason = flush_worker_requests(
            &mut rpc,
            Some(&mut host),
            None,
            &AtomicBool::new(false),
            false,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            reason,
            (id == 3).then_some("staff.map_worker.once_only"),
            "占位冲突不可误报断连"
        );
    }
    assert_eq!(
        pipe.sent()
            .iter()
            .filter(|m| m["result"]["outcome"]["optionId"] == "yes")
            .count(),
        2,
        "两条只读操作均获准"
    );
}
