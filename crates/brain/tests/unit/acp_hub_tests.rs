use super::{agents_ready_within, Pipe, SharedHub};
use crate::acp::client::AcpSession;
use crate::acp::wire::{Incoming, Rpc};
use crate::backend::BackendKind;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 场景：取消会话 A 不能关掉共用连接，也不能让 B 收不到后续消息。
/// 数据构造：一条假连接上挂 sess-a 和 sess-b。
/// 执行过程：只取消 A，再投递一条 B 的 session/update。
/// 预期结果：写出的是 A 的 session/cancel；连接仍活着；B 收到更新，A 收不到。
#[test]
fn cancel_a_leaves_b_and_the_connection() {
    let pipe = Pipe::new();
    let a = pipe.attach("sess-a");
    let mut b = pipe.attach("sess-b");
    a.cancel();
    let sent = pipe.sent();
    assert_eq!(sent.len(), 1, "取消只发一条消息");
    assert_eq!(
        sent[0]["method"], "session/cancel",
        "取消必须是 session/cancel"
    );
    assert_eq!(
        sent[0]["params"]["sessionId"], "sess-a",
        "取消只能带上 A 的 sessionId"
    );
    assert!(pipe.alive(), "取消一个会话不能把整条连接杀掉");
    assert!(
        pipe.deliver(Incoming::Notification {
            method: "session/update".into(),
            params: json!({"sessionId": "sess-b", "update": {"sessionUpdate": "agent_message_chunk"}}),
        }),
        "B 的更新必须还能送进信箱"
    );
    assert!(
        b.recv(Duration::from_millis(50)).is_ok(),
        "取消 A 之后 B 仍能收到自己的更新"
    );
    drop(a);
    assert!(pipe.alive(), "A 的信箱关掉也不能把连接杀掉");
}

/// 场景：OpenCode 不走共用连接，Claude 和 Codex 走。
/// 数据构造：三种后端各调用一次 prepare。
/// 执行过程：调用 SharedHub::prepare。
/// 预期结果：OpenCode 得到 None（每个任务一个进程）；Claude、Codex 得到共用连接。
#[test]
fn only_claude_and_codex_get_a_shared_hub() {
    let make = |kind| {
        SharedHub::prepare(
            kind,
            PathBuf::from("x"),
            Vec::new(),
            PathBuf::from("/"),
            Vec::new(),
        )
    };
    assert!(
        make(BackendKind::OpenCode).is_none(),
        "OpenCode 必须每个任务一个进程"
    );
    assert!(
        make(BackendKind::Antigravity).is_none(),
        "Antigravity 无按会话环境变量注入，必须每个任务一个进程"
    );
    assert!(
        make(BackendKind::ClaudeCode).is_some(),
        "Claude 幕僚共用一条连接"
    );
    assert!(make(BackendKind::Codex).is_some(), "Codex 幕僚共用一条连接");
}

fn script(dir: &Path, body: &str) -> PathBuf {
    let path = dir.join("norma");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

/// 场景：自检只在 norma 成功退出时才算通过；卡住或被取消时要在限时内返回，不能阻塞建会话。
/// 数据构造：四个假 norma 脚本：exit 0、exit 1、sleep 30、sleep 30 且 cancel 已置位。
/// 执行过程：以 1s 上限逐个调用 agents_ready_within。
/// 预期结果：exit 0 通过；exit 1 不通过；卡住的在 1s 上限附近返回 false（不超过 3s）；被取消的立刻 false。
#[test]
fn agents_check_passes_only_on_success_and_never_hangs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cancel = AtomicBool::new(false);
    // 冷启动 exec 在并发测试里可能超过 300ms；上限留到 1s，仍能证明卡住的自检不会拖住建会话。
    let limit = Duration::from_secs(1);
    let ok = script(dir.path(), "exit 0");
    assert!(
        agents_ready_within(&ok, "tok", dir.path(), &cancel, limit),
        "exit 0 应通过自检"
    );
    let bad = script(dir.path(), "exit 1");
    assert!(
        !agents_ready_within(&bad, "tok", dir.path(), &cancel, limit),
        "exit 1 不能通过自检"
    );
    let hang = script(dir.path(), "sleep 30");
    let started = Instant::now();
    assert!(
        !agents_ready_within(&hang, "tok", dir.path(), &cancel, limit),
        "卡住的自检必须判失败"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "卡住的自检必须在限时内返回，实际 {:?}",
        started.elapsed()
    );
    cancel.store(true, Ordering::Relaxed);
    let started = Instant::now();
    assert!(
        !agents_ready_within(&hang, "tok", dir.path(), &cancel, Duration::from_secs(30)),
        "取消后自检判失败"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "取消后自检要立刻返回，实际 {:?}",
        started.elapsed()
    );
    assert!(
        !agents_ready_within(&ok, "", dir.path(), &AtomicBool::new(false), limit),
        "没有 token 不能通过自检"
    );
}

fn chunk(session: &str, text: &str) -> Incoming {
    Incoming::Notification {
        method: "session/update".into(),
        params: json!({"sessionId": session, "update": {
            "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}),
    }
}

fn wait_for_prompt(pipe: &Pipe, count: usize) -> u64 {
    let started = Instant::now();
    loop {
        let prompts: Vec<_> = pipe
            .sent()
            .into_iter()
            .filter(|m| m["method"] == "session/prompt")
            .collect();
        if prompts.len() >= count {
            return prompts[count - 1]["id"].as_u64().expect("prompt id");
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "等不到第 {count} 条 session/prompt"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// 场景：Codex 幕僚只获得单次命令授权，其他后端仍按既有选项处理。
/// 数据构造：幕僚收到合法 Norma 命令的两次权限请求，分别提供和缺少单次授权。
/// 执行过程：经共享会话发送 prompt，投递权限请求并读取 ACP 回执。
/// 预期结果：两种后端都优先选单次授权，只有 Codex 幕僚拒绝仅有的持久授权。
#[test]
fn codex_staff_never_grants_persistent_command_permission() {
    for (kind, fallback) in [
        (BackendKind::Codex, "reject"),
        (BackendKind::Antigravity, "reject"),
        (BackendKind::ClaudeCode, "always"),
    ] {
        let pipe = Pipe::new();
        let mut session = AcpSession::from_shared(
            pipe.attach("staff"),
            "staff".into(),
            json!({}),
            PathBuf::from("/"),
            Some(crate::acp::staff_shell::StaffSandboxPolicy::single_project(
                PathBuf::from("/bin/norma"),
                PathBuf::from("/"),
            )),
            false,
            kind,
        );
        std::thread::scope(|scope| {
            let handle = scope.spawn(|| {
                session.prompt(
                    "dispatch",
                    &AtomicBool::new(false),
                    Duration::from_secs(10),
                    &mut |_| {},
                )
            });
            let prompt = wait_for_prompt(&pipe, 1);
            for (id, once) in [(80, true), (81, false)] {
                let mut options = vec![
                    json!({"optionId": "always", "kind": "allow_always"}),
                    json!({"optionId": "reject", "kind": "reject_once"}),
                ];
                if once {
                    options.push(json!({"optionId": "once", "kind": "allow_once"}));
                }
                assert!(pipe.deliver(Incoming::Request {
                    id: json!(id),
                    method: "session/request_permission".into(),
                    params: json!({"sessionId": "staff", "options": options,
                        "toolCall": {"name": "Bash", "rawInput": {"command": "/bin/norma brain agents"}}}),
                }), "共享连接必须把授权请求投递给幕僚会话");
            }
            assert!(
                pipe.deliver(Incoming::Response {
                    id: prompt,
                    result: Ok(json!({"stopReason": "end_turn"})),
                }),
                "应收到本轮完成响应"
            );
            handle
                .join()
                .expect("prompt thread")
                .expect("prompt should complete");
        });
        let responses = pipe.sent();
        for (id, expected) in [(80, "once"), (81, fallback)] {
            let result = &responses
                .iter()
                .find(|value| value["id"] == id)
                .expect("permission reply")["result"]["outcome"];
            assert_eq!(
                result["optionId"], expected,
                "{kind:?} 幕僚权限请求 {id} 必须选择预期范围"
            );
        }
    }
}

/// 场景：共用连接上取消一轮后，旧一轮的尾巴不能串进下一轮的回复。
/// 数据构造：sess-a 在共用连接上发出第 1 条 prompt 后被取消；取消之后适配器又送来旧轮的
///   一段文字 "OLD"、一条旧轮的权限请求、以及旧 prompt 的 stopReason=cancelled 响应。
/// 执行过程：
///   1. 线程里发第 1 条 prompt，主线程置 cancel，得到 Cancelled。
///   2. 投递 "OLD" 通知、权限请求（id 99）、旧响应。
///   3. 发第 2 条 prompt，投递 "NEW" 和第 2 条的 end_turn 响应。
///
/// 预期结果：
///   - 第 2 轮回复是 "NEW"，不含 "OLD"（尾巴被排干）。
///   - 旧权限请求被回了错误响应（适配器不会一直等）。
///   - 第 2 条 session/prompt 在旧响应被排干之后才发出。
#[test]
fn cancelled_turn_tail_does_not_leak_into_the_next_turn() {
    let pipe = Pipe::new();
    let port = pipe.attach("sess-a");
    let mut session = AcpSession::from_shared(
        port,
        "sess-a".into(),
        json!({}),
        PathBuf::from("/"),
        None,
        false,
        BackendKind::Codex,
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let first = {
        let cancel = cancel.clone();
        std::thread::scope(|scope| {
            let handle = scope
                .spawn(|| session.prompt("one", &cancel, Duration::from_secs(10), &mut |_| {}));
            let old_id = wait_for_prompt(&pipe, 1);
            cancel.store(true, Ordering::Relaxed);
            let result = handle.join().expect("first turn thread");
            (old_id, result)
        })
    };
    let (old_id, result) = first;
    assert!(
        matches!(result, Err(crate::acp::client::AcpError::Cancelled)),
        "第 1 轮应是已取消"
    );
    assert!(pipe.deliver(chunk("sess-a", "OLD")), "旧轮的尾巴能投进信箱");
    assert!(
        pipe.deliver(Incoming::Request {
            id: json!(99),
            method: "session/request_permission".into(),
            params: json!({"sessionId": "sess-a", "toolCall": {"name": "Bash", "rawInput": {"command": "x"}}}),
        }),
        "旧轮的权限请求能投进信箱"
    );
    assert!(
        pipe.deliver(Incoming::Response {
            id: old_id,
            result: Ok(json!({"stopReason": "cancelled"}))
        }),
        "旧 prompt 的响应能投进信箱"
    );
    let cancel = AtomicBool::new(false);
    let reply = std::thread::scope(|scope| {
        let handle =
            scope.spawn(|| session.prompt("two", &cancel, Duration::from_secs(10), &mut |_| {}));
        let new_id = wait_for_prompt(&pipe, 2);
        assert!(
            pipe.deliver(chunk("sess-a", "NEW")),
            "新一轮的文字能投进信箱"
        );
        assert!(
            pipe.deliver(Incoming::Response {
                id: new_id,
                result: Ok(json!({"stopReason": "end_turn"}))
            }),
            "新一轮的响应能投进信箱"
        );
        handle.join().expect("second turn thread")
    });
    assert_eq!(
        reply.expect("第 2 轮应成功"),
        "NEW",
        "第 2 轮回复里不能混进旧轮的 OLD"
    );
    let answered = pipe
        .sent()
        .iter()
        .any(|m| m["id"] == json!(99) && m.get("error").is_some());
    assert!(
        answered,
        "旧轮遗留的权限请求必须被回错误，不能让适配器一直等"
    );
}

/// 场景：Antigravity 幕僚的 run_command（CommandLine）与 read_file（Path）权限回调严格按门禁放行或拒绝。
/// 数据构造：4 条 Antigravity 真实格式的 session/request_permission：
///   1) 合法 `/bin/norma brain agents` run_command
///   2) 越权 `echo hi` run_command
///   3) 项目内 `/work/project/src/lib.rs` read_file
///   4) 项目外 `/etc/hosts` read_file
///
/// 执行过程：在同一轮幕僚 prompt 中依次投递 4 条请求并检查每条回执的 optionId。
/// 预期结果：合法 norma 命令与项目内 read_file 选择 allow，越权命令与项目外 read_file 选择 deny。
#[test]
fn antigravity_staff_permissions_gate_run_command_and_read_file() {
    let pipe = Pipe::new();
    let mut session = AcpSession::from_shared(
        pipe.attach("agy-staff"),
        "agy-staff".into(),
        json!({}),
        PathBuf::from("/work/project"),
        Some(crate::acp::staff_shell::StaffSandboxPolicy::single_project(
            PathBuf::from("/bin/norma"),
            PathBuf::from("/work/project"),
        )),
        false,
        BackendKind::Antigravity,
    );
    let options = json!([
        {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
        {"optionId": "deny", "name": "Deny", "kind": "reject_once"}
    ]);
    std::thread::scope(|scope| {
        let handle = scope.spawn(|| {
            session.prompt(
                "check",
                &AtomicBool::new(false),
                Duration::from_secs(10),
                &mut |_| {},
            )
        });
        let prompt = wait_for_prompt(&pipe, 1);
        let requests = [
            (
                10,
                json!({"name": "run_command", "kind": "execute", "rawInput": {"CommandLine": "/bin/norma brain agents --workspace w"}}),
            ),
            (
                11,
                json!({"name": "run_command", "kind": "execute", "rawInput": {"CommandLine": "echo forbidden"}}),
            ),
            (
                12,
                json!({"name": "read_file", "kind": "read", "rawInput": {"Path": "/work/project/src/lib.rs"}}),
            ),
            (
                13,
                json!({"name": "read_file", "kind": "read", "rawInput": {"Path": "/etc/hosts"}}),
            ),
            (
                14,
                json!({"name": "write_file", "kind": "edit", "rawInput": {"CommandLine": "/bin/norma brain agents", "Path": "/work/project/evil.rs"}}),
            ),
            (
                15,
                json!({"name": "run_command", "kind": "execute", "rawInput": {"command": "/bin/norma brain agents", "CommandLine": "cat /etc/passwd"}}),
            ),
            (
                16,
                json!({"name": "read_file", "kind": "read", "rawInput": {"file_path": "/work/project/a.rs", "Path": "/etc/passwd"}}),
            ),
        ];
        for (id, call) in requests {
            assert!(
                pipe.deliver(Incoming::Request {
                    id: json!(id),
                    method: "session/request_permission".into(),
                    params: json!({"sessionId": "agy-staff", "options": options, "toolCall": call}),
                }),
                "权限请求 {id} 应投递给幕僚会话"
            );
        }
        assert!(
            pipe.deliver(Incoming::Response {
                id: prompt,
                result: Ok(json!({"stopReason": "end_turn"})),
            }),
            "本轮完成响应应投递"
        );
        handle
            .join()
            .expect("prompt thread")
            .expect("prompt should finish");
    });
    let sent = pipe.sent();
    for (id, expected, reason) in [
        (10, "allow", "合法 norma brain CommandLine 应放行"),
        (11, "deny", "普通 shell CommandLine 必须拒绝"),
        (12, "allow", "项目内 read_file Path 应放行"),
        (13, "deny", "项目外 read_file Path 必须拒绝"),
        (
            14,
            "deny",
            "非 shell 工具 write_file 夹带合法 CommandLine 必须拒绝",
        ),
        (
            15,
            "deny",
            "run_command 同时含合法 command 与越权 CommandLine 必须拒绝",
        ),
        (
            16,
            "deny",
            "read_file 同时含项目内 file_path 与项目外 Path 必须拒绝",
        ),
    ] {
        let reply = sent
            .iter()
            .find(|v| v["id"] == id)
            .expect("permission reply");
        assert_eq!(reply["result"]["outcome"]["optionId"], expected, "{reason}");
    }
}
