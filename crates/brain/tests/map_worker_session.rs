//! 使用隔离的 ACP 子进程回放 Worker 工具申请与原生表单，不需要 GUI、网络或模型凭据。
use brain::acp::client::{AcpSession, SessionOptions};
use brain::acp::worker_hosts::{
    WorkerPermissionPolicy, WorkerQuestionReply, WorkspaceQuestionHost,
};
use brain::backend::BackendKind;
use std::sync::{atomic::AtomicBool, mpsc, Arc};
use std::time::Duration;

const ADAPTER: &str = r#"
import json,sys
def send(msg):
    print(json.dumps(dict(jsonrpc='2.0', **msg)),flush=True)
def call(method,params):
    send(dict(id=90,method=method,params=params))
    return json.loads(sys.stdin.readline())['result']
turn=0
for line in sys.stdin:
    frame=json.loads(line)
    method=frame.get('method')
    if 'id' not in frame: continue
    result={}
    if method=='initialize':
        result={'protocolVersion':1,'agentCapabilities':{}}
    elif method=='session/new':
        result={'sessionId':'worker'}
    elif method=='session/prompt':
        turn+=1
        if turn==1:
            cmd="echo '=== routes ==='\nrg -n '/acode/v[0-9]' . --glob '*.ts'"
            response=call('session/request_permission',dict(sessionId='worker',
                toolCall=dict(name='run_command',kind='execute',rawInput=dict(CommandLine=cmd)),
                options=[dict(optionId='yes',kind='allow_once')]))
            value=response['outcome']['optionId']
        else:
            title='使用哪种测试框架？' if turn==2 else '需要人工，请手动登录'
            response=call('elicitation/create',dict(mode='form',toolCallId='question',
                requestedSchema=dict(properties=dict(q1=dict(type='string',title=title)))))
            value=response['action']
        send(dict(method='session/update',params=dict(sessionId='worker',update=dict(
            sessionUpdate='agent_message_chunk',content=dict(type='text',text=str(turn)+'/'+value)))))
        result={'stopReason':'end_turn'}
    send(dict(id=frame['id'],result=result))
"#;

/// 同一 ACP 会话依次申请多行检索、技术选择和人工登录。前两轮无用户交互，第三轮只收到一次登录请求。
/// 模拟用户暂不操作，验证两次表单回执都为 decline，没有代填任何用户答案。
#[test]
fn worker_session_only_surfaces_the_manual_blocker() {
    let root = tempfile::tempdir().expect("隔离项目");
    let timeout = Duration::from_secs(10);
    let cancel = AtomicBool::new(false);
    let options = SessionOptions {
        kind: BackendKind::Antigravity,
        program: "python3".into(),
        args: vec!["-c".into(), ADAPTER.into()],
        cwd: root.path().into(),
        env: vec![("HOME".into(), root.path().display().to_string())],
        meta: None,
        mode: None,
        model: None,
        effort: None,
        effort_config_id: None,
        strict_model: false,
        strict_effort: false,
        handshake_timeout: timeout,
        staff_shell: None,
        staff_sandbox: None,
        deny_all_permissions: false,
    };
    let policy = WorkerPermissionPolicy {
        scope: Default::default(),
        norma_bin: "/usr/local/bin/norma".into(),
        project_roots: vec![root.path().into()],
        brain_state_root: None,
    };
    let mut session =
        AcpSession::start_map_worker_cancellable(&options, policy, &cancel).expect("创建隔离会话");
    let (tx, rx) = mpsc::channel();
    session.set_workspace_question_host(Some(WorkspaceQuestionHost::new(
        "map1",
        Arc::new(move |request| {
            tx.send(request.items[0].prompt.clone()).expect("记录问题");
            let (answer, reply) = mpsc::channel();
            answer
                .send(WorkerQuestionReply { answers: None })
                .expect("拒绝");
            reply
        }),
    )));
    let results =
        ["检索", "测试", "登录"].map(|task| session.prompt(task, &cancel, timeout, &mut |_| {}));
    session.terminate();
    assert_eq!(
        results.map(|r| r.expect("回合结束")),
        ["1/yes", "2/decline", "3/decline"],
        "同一会话连续三轮并准确回传"
    );
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        ["需要人工，请手动登录"],
        "技术选择不能弹给用户"
    );
}
