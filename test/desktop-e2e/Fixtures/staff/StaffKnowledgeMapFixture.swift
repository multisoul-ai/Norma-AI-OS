import Foundation
import E2EKit

/// 工作空间常驻幕僚知识地图 E2E 夹具：提供脚本化 ACP 适配器，真实执行 `Search`、`map create/patch/expand-fog/set-node-status`
/// 与 `task assign`（含单 Worker 复用 `--worker`）全链路 CLI。
public enum StaffKnowledgeMapFixture {
    public static func install(in parent: URL? = nil) throws -> URL {
        let root = (parent ?? URL(fileURLWithPath: "/private/tmp"))
            .appendingPathComponent("norma-staff-kmap-\(UUID().uuidString)")
        for directory in ["bin", "adapters/node_modules/.bin"] {
            try FileManager.default.createDirectory(
                at: root.appendingPathComponent(directory),
                withIntermediateDirectories: true
            )
        }
        // 刻意将全局 staff_auto_dispatch 设为 false，验证用户在建图决策卡「同意并持续推进」后仍能全自动推进 AI 节点。
        let cfg = #"{"enabled":true,"backend":"claude","strategy":"speed","speak":false,"summary":"off","autonomy":{"assign_followups":false,"staff_auto_dispatch":false}}"#
        try Data(cfg.utf8).write(to: root.appendingPathComponent("config.json"))
        try Data("export PATH=\"\(root.path)/bin:$PATH\"\n".utf8)
            .write(to: root.appendingPathComponent(".zshrc"))
        for (path, script) in [
            ("bin/claude", StaffWorker.script),
            ("adapters/node_modules/.bin/claude-agent-acp", adapterScript),
        ] {
            let file = root.appendingPathComponent(path)
            try Data(script.utf8).write(to: file)
            try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: file.path)
        }
        return root
    }

    public static func workspaceMapFiles(_ root: URL) -> [URL] {
        let wsRoot = root.appendingPathComponent("workspaces")
        let all = FileManager.default
            .enumerator(at: wsRoot, includingPropertiesForKeys: nil)?
            .allObjects as? [URL] ?? []
        return all.filter {
            $0.pathExtension == "json"
                && !$0.lastPathComponent.hasSuffix(".worker.json")
                && $0.deletingLastPathComponent().lastPathComponent == "maps"
        }
    }

    public static func workspaceWorkerRunFiles(_ root: URL) -> [URL] {
        let wsRoot = root.appendingPathComponent("workspaces")
        let all = FileManager.default
            .enumerator(at: wsRoot, includingPropertiesForKeys: nil)?
            .allObjects as? [URL] ?? []
        return all.filter {
            $0.lastPathComponent.hasSuffix(".worker.json")
                && $0.deletingLastPathComponent().lastPathComponent == "maps"
        }
    }

    public static func workspaceWorkerTraceFiles(_ root: URL) -> [URL] {
        let wsRoot = root.appendingPathComponent("workspaces")
        let all = FileManager.default
            .enumerator(at: wsRoot, includingPropertiesForKeys: nil)?
            .allObjects as? [URL] ?? []
        return all.filter {
            $0.lastPathComponent.hasSuffix(".trace.jsonl")
                && $0.deletingLastPathComponent().lastPathComponent == "maps"
        }
    }

    public static func readJSON(_ url: URL) -> [String: Any]? {
        guard let data = try? Data(contentsOf: url) else { return nil }
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
    }

    public static func readJSONL(_ url: URL) -> [[String: Any]] {
        guard let text = try? String(contentsOf: url, encoding: .utf8) else { return [] }
        return text.split(separator: "\n").compactMap { line in
            (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any]
        }
    }

    static let adapterScript = #"""
    #!/usr/bin/env python3
    import json, os, re, shlex, subprocess, sys, time

    root = os.environ['NORMA_BRAIN_DIR']
    autonomy = os.path.exists(os.path.join(root,'autonomy-test'))
    full_test = os.path.exists(os.path.join(root, 'full-autonomy-test'))
    if full_test and not os.environ.get('NORMA_SOCKET','').startswith('/tmp/norma-e2e-'):
        raise RuntimeError('full autonomy fixture requires an isolated E2E socket')

    def send(val):
        print(json.dumps(val), flush=True)

    def emit_plan(sid, entries):
        send({'jsonrpc':'2.0','method':'session/update','params':{
            'sessionId':sid,'update':{'sessionUpdate':'plan','entries':entries}}})

    def emit_tool(sid, tid, title, raw_input, status='completed', delay=0.14):
        send({'jsonrpc':'2.0','method':'session/update','params':{
            'sessionId':sid,'update':{'sessionUpdate':'tool_call','toolCallId':tid,'title':title,'rawInput':raw_input}}})
        time.sleep(delay)
        send({'jsonrpc':'2.0','method':'session/update','params':{
            'sessionId':sid,'update':{'sessionUpdate':'tool_call_update','toolCallId':tid,'status':status}}})

    def stream_reply(sid, chunks, delay=0.10):
        for chunk in chunks:
            send({'jsonrpc':'2.0','method':'session/update','params':{
                'sessionId':sid,'update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':chunk}}}})
            time.sleep(delay)

    def read():
        line = sys.stdin.readline()
        if not line:
            sys.exit(0)
        return json.loads(line)

    def record(name, val):
        with open(os.path.join(root, name), 'a') as f:
            f.write(json.dumps(val, ensure_ascii=False) + '\n')

    counter = 100
    def req_perm(sid, tool_call):
        global counter
        counter += 1
        tool_call['toolCallId'] = str(counter)
        send({'jsonrpc':'2.0','id':counter,'method':'session/request_permission','params':{
            'sessionId':sid,
            'toolCall':tool_call,
            'options':[{'optionId':'yes','kind':'allow_once'},{'optionId':'no','kind':'reject_once'}]}})
        while True:
            ans = read()
            if ans.get('id') == counter:
                break
        return ans.get('result',{}).get('outcome',{}).get('optionId') == 'yes'

    def ask_human(sid):
        send({'jsonrpc':'2.0','id':701,'method':'elicitation/create','params':{
            'sessionId':sid,'mode':'form','toolCallId':'human-choice','requestedSchema':{'properties':{
            'q1':{'type':'string','title':'Human required: choose a label' if is_en else '需要人工选择标签',
                  'oneOf':[{'const':'A'},{'const':'B'}]}}}}})
        record('worker_question.jsonl',read().get('result',{}))

    def run_cmd(sid, argv):
        cmd = shlex.join(argv)
        allowed = req_perm(sid, {'name':'Bash','kind':'execute','rawInput':{'command':cmd}})
        record('commands.jsonl', {'argv': argv, 'allowed': allowed})
        if not allowed:
            return None
        res = subprocess.run(argv, capture_output=True, text=True, timeout=30)
        record('results.jsonl', {'argv': argv, 'code': res.returncode, 'out': res.stdout, 'err': res.stderr})
        return res

    def unwrap_brain_output(raw):
        try:
            env = json.loads(raw)
            if isinstance(env, dict):
                out = env.get('result', {}).get('Brain', {}).get('output')
                if isinstance(out, str):
                    return json.loads(out)
                return env
        except Exception:
            pass
        return {}

    def find_norma_bin(text):
        m = re.search(r"命令速查（都以 (.*?) brain 开头）", text)
        if m:
            parts = shlex.split(m.group(1))
            if parts:
                return parts[0]
        m2 = re.search(r"'([^']+)' brain map get", text)
        if m2:
            return m2.group(1)
        return 'norma'

    def extract_state(text):
        for marker in ('## 工作空间实时状态\n', '状态变化：'):
            if marker in text:
                tail = text.split(marker, 1)[1].strip()
                dec = json.JSONDecoder()
                try:
                    obj, _ = dec.raw_decode(tail)
                    return obj
                except Exception:
                    pass
        return {}

    def extract_worker_map_json(text):
        marker = '## 当前推进图完整快照\n```json\n'
        if marker in text:
            body = text.split(marker, 1)[1].split('\n```', 1)[0]
            try:
                return json.loads(body)
            except Exception:
                pass
        return {}

    is_map_worker = os.environ.get('NORMA_BRAIN_TOKEN', '').startswith('mw-')
    cached_bin = 'norma'
    cached_state = {}
    worker_map_id = None
    worker_turn = 0
    is_en = False

    while True:
        msg = read()
        method, mid = msg.get('method'), msg.get('id')
        if method == 'initialize':
            send({'jsonrpc':'2.0','id':mid,'result':{'protocolVersion':1,'agentCapabilities':{}}})
        elif method == 'session/new':
            sid_out = 'acp-map-worker-1' if is_map_worker else 'ws-staff-1'
            if is_map_worker:
                record('worker_sessions.jsonl', {'sid': sid_out, 'ws': os.environ.get('NORMA_WORKSPACE_ID', '')})
            send({'jsonrpc':'2.0','id':mid,'result':{'sessionId':sid_out}})
        elif method in ('session/set_mode', 'session/set_model', 'session/set_config_option'):
            send({'jsonrpc':'2.0','id':mid,'result':{}})
        elif method == 'session/prompt':
            text = ''.join(p.get('text', '') for p in msg['params']['prompt'])
            is_en = is_en or 'Ship Progress Map V2' in text or 'Please chart a Progress Map' in text
            record('prompts.jsonl', {'role': 'map_worker' if is_map_worker else 'staff', 'text': text})
            sid = msg['params']['sessionId']
            found_bin = find_norma_bin(text)
            if found_bin != 'norma':
                cached_bin = found_bin

            if is_map_worker and full_test:
                # 只发 ACP 元数据。中文先询问越界读取，英文先询问删除；两者都不访问目标文件。
                def permission(number, kind):
                    path = os.path.join(root, 'outside.txt') if kind == 'read' else 'sample.txt'
                    send({'jsonrpc':'2.0','id':number,'method':'session/request_permission','params':{
                        'sessionId':sid, 'toolCall':{'name':kind.title(),'kind':kind,
                            'toolCallId':str(number),'rawInput':{'file_path':path}},
                        'options':[{'optionId':'forever','kind':'allow_always'},
                                   {'optionId':'one-' + str(number),'kind':'allow_once'},
                                   {'optionId':'no','kind':'reject_once'}]}})

                first, following = ('delete','read') if is_en else ('read','delete')
                permission(811, first)
                title = 'Human required: choose the label your team uses for the final handoff. This label will appear on every page of the delivery report.' if is_en else '需要人工选择标签。请根据团队内部约定选择交付报告使用的标签，选定的标签将显示在本次交付报告每一页的标题旁。'
                send({'jsonrpc':'2.0','id':813,'method':'elicitation/create','params':{
                    'sessionId':sid,'mode':'form','toolCallId':'human-label','requestedSchema':{
                        'properties':{'q1':{'type':'string','title':title,
                            'oneOf':[{'const':'A'},{'const':'B'}]}}}}})
                while True:
                    reply = read()
                    if reply.get('method') == 'session/cancel':
                        send({'jsonrpc':'2.0','id':mid,'result':{'stopReason':'cancelled'}})
                        break
                    record('full_replies.jsonl',reply)
                    if reply.get('id') == 811:
                        permission(812, following)
                continue

            if text.startswith('独立只读复核'):
                assert not is_map_worker
                data = json.loads(text.splitlines()[-1])
                assert data['artifact'].startswith('demo ') and data['evidence']
                record('reviews.jsonl', {'id': data['review_id'], 'node':data['node']})
                if not os.path.exists(os.path.join(root,'allow-review')):
                    for _ in range(900):
                        if os.path.exists(os.path.join(root,'allow-review')): break
                        time.sleep(.1)
                    else: raise TimeoutError('review fixture awaiting visual confirmation')
                reply = {k:data[k] for k in ('attempt_id','review_id','evidence')}
                reply.update(decision='pass', reason='verified')
                stream_reply(sid, [json.dumps(reply)])
                send({'jsonrpc':'2.0','id':mid,'result':{'stopReason':'end_turn'}})
                continue

            if is_map_worker and 'NORMA_RESULT_V1' in text:
                worker_turn += 1
                data = json.loads(text.splitlines()[-1])
                reply = {k:data[k] for k in ('attempt_id','turn_id','node_id')}
                record('turns.jsonl', dict(reply, sid=sid, pid=os.getpid()))
                emit_plan(sid, [{'status':'in_progress','content':'Checking project'}])
                if worker_turn == 1:
                    for _ in range(9000):
                        if os.path.exists(os.path.join(root,'allow-work')): break
                        time.sleep(.1)
                    else: raise TimeoutError('worker fixture awaiting visual confirmation')
                    reply.update(outcome='continue',summary='More checks required',evidence=[])
                else:
                    check = data['check']
                    with open(check['artifact'],'w') as f: f.write('demo ' + data['turn_id'])
                    tid = 'check-' + str(worker_turn)
                    for update in [
                        {'sessionUpdate':'tool_call','toolCallId':tid,'kind':'execute','title':'Check',
                         'rawInput':{'cwd':os.getcwd(),'command':check['command']}},
                        {'sessionUpdate':'tool_call_update','toolCallId':tid,'status':'completed',
                         '_meta':{'terminal_exit':{'terminal_id':tid,'exit_code':0,'signal':None}},
                         'content':[{'type':'content','content':{'type':'text','text':check['success']}}]}]:
                        send({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':sid,'update':update}})
                    reply.update(outcome='submitted', summary='Verified', evidence=[tid])
                stream_reply(sid, ['NORMA_RESULT_V1 ' + json.dumps(reply)])
                send({'jsonrpc':'2.0','id':mid,'result':{'stopReason':'end_turn'}})
                continue

            if is_map_worker:
                worker_turn += 1
                if autonomy:
                    if worker_turn == 1:
                        snap = extract_worker_map_json(text)
                        worker_map_id = snap['map_id']
                        rev = snap['revision']
                        if os.path.exists(os.path.join(root,'stop-test')):
                            result=run_cmd(sid,[cached_bin,'brain','map','set-node-status',worker_map_id,'--rev',str(rev),'--node','n_research','--status','running'])
                            assert result and result.returncode == 0
                            allowed = req_perm(sid, {'name':'Read','kind':'read','rawInput':{'file_path':os.path.join(root,'outside.txt')}})
                            record('worker_permission.jsonl',{'allowed':allowed})
                            ask_human(sid)
                            send({'jsonrpc':'2.0','id':mid,'result':{'stopReason':'end_turn'}})
                            continue
                        search = "echo '=== routes ==='\nrg -n '/acode/v[0-9]' . --glob '*.ts'"
                        ok = req_perm(sid, {'name':'run_command','kind':'execute','rawInput':{'CommandLine':search}})
                        record('autonomy.jsonl', {'search':ok})
                        if not ok:
                            raise RuntimeError('project search denied')
                    if worker_turn == 2:
                        send({'jsonrpc':'2.0','id':700,'method':'elicitation/create','params':{
                            'mode':'form','toolCallId':'implementation','requestedSchema':{'properties':{
                            'q1':{'type':'string','title':'使用哪种单测框架？'}}}}})
                        answer = read()
                        record('autonomy.jsonl', {'question':answer.get('result',{}).get('action')})
                        # 模拟修复后重跑同一检查，验证失败与恢复都留在当前 Worker 回合。
                        for actual in ['broken','fixed']:
                            with open('fixture-result.txt', 'w') as fixture:
                                fixture.write(actual)
                            result = run_cmd(sid, ['/usr/bin/grep','-q','fixed','fixture-result.txt'])
                            if result is None:
                                raise RuntimeError('test unexpectedly required permission')
                            record('autonomy.jsonl', {'test_exit':result.returncode})
                    if worker_turn <= 3:
                        node = ['n_research','n_proto','n_exec'][worker_turn-1]
                        for status in ['running','done']:
                            argv = [cached_bin,'brain','map','set-node-status', worker_map_id,'--rev',str(rev),'--node',node,'--status',status]
                            if status == 'done':
                                argv.extend(['--summary','Checked ' + node])
                            result = run_cmd(sid,argv)
                            if not result or result.returncode:
                                raise RuntimeError('node update failed')
                            rev = unwrap_brain_output(result.stdout).get('revision',rev+1)
                    record('autonomy.jsonl', {'turn':worker_turn})
                    stream_reply(sid,['Step complete'],delay=0.04)
                    send({'jsonrpc':'2.0','id':mid,'result':{'stopReason':'end_turn'}})
                    continue
                if worker_turn == 1:
                    snap = extract_worker_map_json(text)
                    worker_map_id = snap.get('map_id')
                    rev = int(snap.get('revision') or 1)
                    send({'jsonrpc':'2.0','method':'session/update','params':{
                        'sessionId':sid,'update':{'sessionUpdate':'agent_thought_chunk','content':{'type':'text','text':'Checking ready steps' if is_en else '分析推进图前沿节点并并行推进'}}}})
                    emit_tool(sid, 'mw-tool-1', 'Read', {'file_path': os.path.join(os.getcwd(), 'README.md')}, delay=0.10)
                    # 验证 BrainRole::MapWorker 隔离门禁：越权调用 wish list 必须被宿主拒绝。
                    guard_res = subprocess.run([cached_bin, 'brain', 'wish', 'list'], capture_output=True, text=True, timeout=20)
                    record('worker_guard_check.jsonl', {'cmd': 'wish list', 'code': guard_res.returncode, 'out': guard_res.stdout, 'err': guard_res.stderr})
                # 故意每轮只做一步，第二步必须由宿主在原会话自动续跑，不能等用户点击。
                if worker_turn <= 2 and worker_map_id:
                    nid, summary = [
                        ('n_research', 'Audited module boundaries and dependencies.' if is_en else '完成模块边界与依赖调研'),
                        ('n_proto', 'Built and tested the prototype.' if is_en else '完成核心原型实现与单测验证'),
                    ][worker_turn - 1]
                    record('worker_steps.jsonl', {'turn': worker_turn, 'node': nid, 'sid': sid})
                    r1 = run_cmd(sid, [cached_bin, 'brain', 'map', 'set-node-status', worker_map_id, '--rev', str(rev), '--node', nid, '--status', 'running'])
                    if r1 and r1.returncode == 0:
                        rev = int(unwrap_brain_output(r1.stdout).get('revision', rev + 1))
                    r2 = run_cmd(sid, [cached_bin, 'brain', 'map', 'set-node-status', worker_map_id, '--rev', str(rev), '--node', nid, '--status', 'done', '--summary', summary])
                    if r2 and r2.returncode == 0:
                        rev = int(unwrap_brain_output(r2.stdout).get('revision', rev + 1))
                    stream_reply(sid, [summary], delay=0.08)
                else:
                    record('worker_followup.jsonl', {'turn': worker_turn, 'map_id': worker_map_id, 'text': text})
                    # 复用会话后仍自动批准工具。需要本人决定的问题可跳过，跳过后不重试。
                    allowed = req_perm(sid, {'name':'Read', 'kind':'read', 'rawInput':{'file_path':os.path.join(root, 'outside.txt')}})
                    record('worker_permission.jsonl', {'turn':worker_turn, 'allowed':allowed})
                    ask_human(sid)
                send({'jsonrpc':'2.0','id':mid,'result':{'stopReason':'end_turn'}})
                continue

            st = extract_state(text)
            if st:
                cached_state = st
            intent_sec = text.split('## 本轮操作意图', 1)[1] if '## 本轮操作意图' in text else ''

            areas = cached_state.get('workspace_projects') or []
            project_name = areas[0]['name'] if areas else 'E2E Project'
            project_root = areas[0]['root'] if areas else ''
            fmap = cached_state.get('focused_map') or {}

            expand_m = re.search(r'map expand-fog (\S+) --rev (\d+) --fog ([a-zA-Z0-9_-]+)', intent_sec)
            chart_m = re.search(r'map create --wish ([a-zA-Z0-9_-]+)', intent_sec)

            chunks = ['收到，已同步最新工作空间进展。'] if not is_en else ['Workspace state synced.']

            if expand_m:
                map_id, rev_s, fog_id = expand_m.group(1), expand_m.group(2), expand_m.group(3)
                emit_plan(sid, [
                    {'status':'in_progress','content':'Expand fog node' if is_en else '拆解迷雾节点子步骤'}
                ])
                payload = {
                    'nodes': [
                        {'id':'n_fog_a','title':'Verify edge cases' if is_en else '验证边界方案','question_or_goal':'Validate invariants' if is_en else '补齐边界校验与单测','category':'execution','actor':'ai','area_id':project_name,'blocked_by':[]},
                        {'id':'n_fog_b','title':'Review checklist' if is_en else '确认验收清单','question_or_goal':'Manual checklist review' if is_en else '人工核对核心交互清单','category':'grilling','actor':'hitl','area_id':project_name,'blocked_by':['n_fog_a']}
                    ],
                    'exit_node_ids': ['n_fog_b'],
                    'resolution_summary': 'Expanded fog into validation & checklist' if is_en else '已将迷雾拆解为边界校验与验收清单两步'
                }
                tmp = os.path.join(os.getcwd(), '.tmp-expand.json')
                with open(tmp, 'w') as f:
                    json.dump(payload, f, ensure_ascii=False)
                run_cmd(sid, [cached_bin, 'brain', 'map', 'expand-fog', map_id, '--rev', rev_s, '--fog', fog_id, '--json-file', tmp])
                emit_plan(sid, [
                    {'status':'completed','content':'Expand fog node' if is_en else '拆解迷雾节点子步骤'}
                ])
                chunks = (
                    ['Expanded the fog node into two concrete steps.']
                    if is_en else
                    ['已拨开战争迷雾，展开为 **验证边界方案（⚡ AI）** 与 **确认验收清单（👤 人决策）**。']
                )
            elif chart_m and not (autonomy and '回合交卷' in text):
                wish_id = chart_m.group(1)
                emit_plan(sid, [
                    {'status':'in_progress','content':'Search workspace & chart Progress Map' if is_en else '检索项目并拆解推进图'}
                ])
                # 实测 Search 权限在项目根目录放行，不因路径字段遗漏首次失败。
                if project_root:
                    search_ok = req_perm(sid, {'name':'Search','kind':'search','rawInput':{'root':project_root,'query':'README'}})
                    record('search_perm.jsonl', {'root': project_root, 'allowed': search_ok})
                emit_tool(sid, 'tc-chart-1', 'Search', {'root': project_root or '.'}, delay=0.16)
                payload = {
                    'destination_summary': 'Ship Progress Map V2' if is_en else '完成推进图 V2 验收上线',
                    'notes': 'Charted by workspace Staff' if is_en else '由工作空间常驻幕僚自动拆解',
                    'area_id': project_name,
                    'nodes': [
                        {'id':'n_research','title':'Audit codebase' if is_en else '调研现有实现','question_or_goal':'Map boundaries & dependencies' if is_en else '梳理模块边界与依赖','category':'research','actor':'ai','area_id':project_name,'blocked_by':[]},
                        {'id':'n_proto','title':'Build prototype' if is_en else '实现核心原型','question_or_goal':'Implement core flow & tests' if is_en else '按调研结果落地原型与校验','category':'prototype','actor':'ai','area_id':project_name,'blocked_by':['n_research']},
                        {'id':'n_design','title':'Approve protocol' if is_en else '拍板接口方案','question_or_goal':'Confirm schema & interaction gate' if is_en else '确认协议与核心交互决策后继续','category':'grilling','actor':'hitl','area_id':project_name,'blocked_by':['n_proto']},
                        {'id':'n_fog','title':'TBD: migration' if is_en else '待定：迁移细节','question_or_goal':'Expand once audit completes' if is_en else '待调研后展开具体迁移步骤','category':'fog','actor':'ai','area_id':project_name,'blocked_by':['n_design']},
                        {'id':'n_exec','title':'Implement core' if is_en else '实现核心代码','question_or_goal':'Deliver code & unit tests' if is_en else '按方案落地并补齐单测','category':'execution','actor':'ai','area_id':project_name,'blocked_by':['n_design','n_fog']},
                        {'id':'dest','title':'Ship & verify' if is_en else '验收上线','question_or_goal':'Pass all checks & visual QA' if is_en else '通过全部检查并最终验收','category':'destination','actor':'hitl','area_id':project_name,'blocked_by':['n_exec']}
                    ]
                }
                if os.path.exists(os.path.join(root,'stop-test')):
                    payload['nodes'][0]['question_or_goal']='Check module boundaries, cross-project dependencies and the links between each verification step before starting the next task.'
                if autonomy:
                    payload['nodes']=[n for n in payload['nodes'] if n['id'] not in ['n_design','n_fog']]
                    payload['nodes'][2]['blocked_by']=['n_proto']
                tmp = os.path.join(os.getcwd(), '.tmp-chart.json')
                with open(tmp, 'w') as f:
                    json.dump(payload, f, ensure_ascii=False)
                res = run_cmd(sid, [cached_bin, 'brain', 'map', 'create', '--wish', wish_id, '--json-file', tmp])
                # 同步实测 map patch 支持 {"ops":[...]} 包裹对象与项目显示名解析。
                if res and res.returncode == 0:
                    created_obj = unwrap_brain_output(res.stdout)
                    mid_created = created_obj.get('map_id')
                    if mid_created:
                        patch_tmp = os.path.join(os.getcwd(), '.tmp-patch.json')
                        with open(patch_tmp, 'w') as pf:
                            json.dump({'ops':[{'op':'set_notes','notes':'Verified wrapped patch ops'}]}, pf)
                        run_cmd(sid, [cached_bin, 'brain', 'map', 'patch', mid_created, '--rev', '1', '--json-file', patch_tmp])
                emit_plan(sid, [
                    {'status':'completed','content':'Search workspace & chart Progress Map' if is_en else '检索项目并拆解推进图'}
                ])
                chunks = (
                    ['Progress Map is ready. Review the AI vs Human steps and approve below to start continuous execution.']
                    if is_en else
                    ['已为你拆解推进图并清晰标出 **⚡ AI 自动执行** 与 **👤 人工决策/验收** 节点。确认下方决策卡并选择智能体后，我将持续自动推进所有 AI 任务。']
                )
            elif os.path.exists(os.path.join(root, 'worker_permission.jsonl')):
                chunks = ['Worker stopped after the question was skipped.' if is_en else '已跳过人工问题，Worker 停止执行。']
            elif '回合交卷' in text or 'ACP Worker report' in text or (fmap and fmap.get('execution_approved')):
                record('super_wakeup.jsonl', {'map_id': fmap.get('id'), 'rev': fmap.get('revision')})
                chunks = (
                    ['ACP Worker completed the research and prototype steps and reached the human approval gate.']
                    if is_en else
                    ['专属 ACP Worker 已完成「调研现有实现」与「实现核心原型」并更新推进图，现抵达 **👤 人工决策关卡（拍板接口方案）**，请在下方决策卡拍板确认。']
                )

            if autonomy and not os.path.exists(os.path.join(root, 'worker_permission.jsonl')) and ('回合交卷' in text or (fmap and fmap.get('execution_approved'))):
                chunks=['All three steps verified.' if is_en else '已核对三步结果，请验收。']
            stream_reply(sid, chunks, delay=0.10)
            send({'jsonrpc':'2.0','id':mid,'result':{'stopReason':'end_turn'}})
        elif mid is not None:
            if full_test and is_map_worker and mid == 813:
                record('full_replies.jsonl',msg)
                continue
            send({'jsonrpc':'2.0','id':mid,'result':{}})
    """#
}
