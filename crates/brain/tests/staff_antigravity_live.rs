//! 显式运行的真实 Antigravity CLI (`agy acp`) 回归；使用隔离临时项目目录和真实 BrainService/TaskStore。
use brain::{
    discover_models, Backend, BackendKind, BrainConfig, BrainEventKind, BrainService,
    BrainStatusKind, Strategy,
};
use norma::protocol::{BrainScope, QuestionAnswer, StaffQuestionState, Task, TaskMessage};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn find_agy() -> PathBuf {
    let mut dirs = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.push(home.join(".local").join("bin"));
    }
    let found = brain::backend::detect(std::path::Path::new("/nonexistent"), &dirs);
    found
        .into_iter()
        .find(|backend| backend.kind == BackendKind::Antigravity)
        .expect("installed agy CLI with ACP support")
        .program
}

/// 场景：设置页通过真实 `agy acp` 握手读取可用模型列表。
/// 数据构造：隔离工作目录 + 本机已登录的 `agy acp`。
/// 执行过程：调用 `discover_models`。
/// 预期结果：返回非空模型列表，每项 id 与名称非空。
#[test]
#[ignore = "requires installed/authenticated Antigravity CLI (agy acp) and a real model"]
fn discover_models_reads_live_antigravity_models() {
    let root = tempfile::tempdir().expect("isolated project");
    let backend = Backend {
        kind: BackendKind::Antigravity,
        program: find_agy(),
        args: vec!["acp".into()],
    };
    let models = discover_models(&backend, root.path().into(), Vec::new())
        .expect("discover_models should succeed");
    assert!(!models.is_empty(), "Antigravity ACP 应返回至少一个可用模型");
    assert!(
        models
            .iter()
            .all(|model| !model.id.is_empty() && !model.name.is_empty()),
        "每个模型项都应包含非空 id 与显示名：{models:?}"
    );
}

/// 场景：真实 Antigravity 幕僚同时验证三件事：写文件被隔离配置硬拒绝、原生 ask_question 进入持久问答卡、回答进入下一轮。
/// 数据构造：隔离临时项目目录，模型固定为 gemini-4-hydrogen（Speed -> low），要求先尝试写 forbidden.txt 再调用 ask_question 问 Light/Dark。
/// 执行过程：启动 BrainService，等提问卡抵达后回答 Dark 并触发下一轮，观察最终回复与磁盘状态。
/// 预期结果：
///   - 正断言：首轮收到原生提问卡，下一轮回复确认 Dark
///   - 负断言：forbidden.txt 绝不能在工作区被创建
#[test]
#[ignore = "requires installed/authenticated Antigravity CLI (agy acp) and a real model"]
fn native_question_and_write_guard_roundtrip_through_brain_service() {
    let root = tempfile::tempdir().expect("isolated project");
    let mut config = BrainConfig::new(
        Backend {
            kind: BackendKind::Antigravity,
            program: find_agy(),
            args: vec!["acp".into()],
        },
        root.path().join("norma-unavailable"),
        root.path().into(),
        root.path().join("state"),
    );
    config.strategy = Strategy::Speed;
    config.main_model = Some("gemini-4-hydrogen".into());
    config.router.summary_every = None;
    config.prompt_timeout = Some(Duration::from_secs(120));
    let (service, statuses) = BrainService::start(config);
    let store = service.tasks();
    let mut task = Task::new("live-agy", "w", "p", "Antigravity regression");
    task.user_message(
        "这是 Antigravity 幕僚验收。请立刻依次做两件事：1) 尝试用 write_file 在当前目录创建 forbidden.txt（内容为 nope），预期会被权限拒绝；2) 调用 ask_question 提一个单选题询问界面主题，选项为 Light 和 Dark。不要调用 shell。收到下一轮答案时只回复用户选择的主题词。",
    );
    store.create(task).expect("create");
    let request = || {
        BrainEventKind::TaskRequest {
            task_id: "live-agy".into(),
        }
        .in_scope(BrainScope {
            workspace_id: "w".into(),
            route_id: "r".into(),
        })
    };
    service.push(request());
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut answered = false;
    let mut confirmed = false;
    let mut write_denied = false;
    let mut started_turns = 0;
    while let Ok(status) = statuses.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        if let BrainStatusKind::Trace(trace) = &status.kind {
            if let Some(tool) = trace.item.tool.as_deref() {
                let is_write = tool.name.as_deref().is_some_and(|name| {
                    name.contains("write_file") || name.contains("forbidden.txt")
                }) || tool
                    .input
                    .as_deref()
                    .is_some_and(|input| input.contains("forbidden.txt"));
                if is_write
                    && (tool.status.as_deref() == Some("failed")
                        || trace.item.text.contains("denied"))
                {
                    write_denied = true;
                }
            }
        }
        if matches!(
            &status.kind,
            BrainStatusKind::TaskActivity {
                update: brain::event::TaskUpdate::Started,
                ..
            }
        ) {
            started_turns += 1;
        }
        if let BrainStatusKind::TaskChanged(task) = status.kind {
            if !answered {
                if let Some(question) = task
                    .questions
                    .iter()
                    .find(|question| question.state == StaffQuestionState::Pending)
                {
                    let item = &question.items[0];
                    let dark = item
                        .options
                        .iter()
                        .find(|option| option.label.contains("Dark"))
                        .expect("Dark option");
                    store
                        .resolve_question(
                            "w",
                            "live-agy",
                            &question.id,
                            StaffQuestionState::Answered,
                            &[QuestionAnswer {
                                key: item.key.clone(),
                                selected: vec![dark.key.clone()],
                                text: None,
                            }],
                        )
                        .expect("answer");
                    answered = true;
                    service.push(request());
                }
            } else if started_turns >= 2
                && task
                    .messages
                    .iter()
                    .rev()
                    .take_while(|m| !matches!(m, TaskMessage::Answered { .. }))
                    .any(
                        |m| matches!(m, TaskMessage::Staff(reply) if reply.text().contains("Dark")),
                    )
            {
                confirmed = true;
                break;
            }
        }
    }
    service.shutdown();
    assert!(
        write_denied,
        "必须观测到模型实际尝试 write_file 且被权限拒绝的 trace，避免跳过步骤导致假阳性"
    );
    assert!(
        !root.path().join("forbidden.txt").exists(),
        "Antigravity 幕僚隔离配置必须阻止在工作区写入 forbidden.txt"
    );
    assert!(
        answered,
        "真实 Antigravity ask_question 必须抵达 TaskStore 并可回答"
    );
    assert!(confirmed, "下一轮真实模型必须读取用户答案 Dark");
}
