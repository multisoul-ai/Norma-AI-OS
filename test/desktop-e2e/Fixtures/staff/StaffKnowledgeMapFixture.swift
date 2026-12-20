import Foundation
import E2EKit

/// 工作空间常驻幕僚知识地图 E2E 夹具：提供脚本化 ACP 适配器，真实执行 `Search`、`map create/patch/expand-fog/set-node-status`
/// 与 `task assign`（含单 Worker 复用 `--worker`）全链路 CLI。
public enum StaffKnowledgeMapFixture {
    public static func install() throws -> URL {
        let root = URL(fileURLWithPath: "/private/tmp")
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
        return all.filter { $0.pathExtension == "json" && $0.deletingLastPathComponent().lastPathComponent == "maps" }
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
        m = re.search(r'命令速查（都以 (.*?) brain 开头）', text)
        if m:
            parts = shlex.split(m.group(1))
            if parts:
                return parts[0]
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

    cached_bin = 'norma'
    cached_state = {}

    while True:
        msg = read()
        method, mid = msg.get('method'), msg.get('id')
        if method == 'initialize':
            send({'jsonrpc':'2.0','id':mid,'result':{'protocolVersion':1,'agentCapabilities':{}}})
        elif method == 'session/new':
            send({'jsonrpc':'2.0','id':mid,'result':{'sessionId':'ws-staff-1'}})
        elif method in ('session/set_mode', 'session/set_model'):
            send({'jsonrpc':'2.0','id':mid,'result':{}})
        elif method == 'session/prompt':
            text = ''.join(p.get('text', '') for p in msg['params']['prompt'])
            record('prompts.jsonl', {'text': text})
            sid = msg['params']['sessionId']
            found_bin = find_norma_bin(text)
            if found_bin != 'norma':
                cached_bin = found_bin
            st = extract_state(text)
            if st:
                cached_state = st
            intent_sec = text.split('## 本轮操作意图', 1)[1] if '## 本轮操作意图' in text else ''
            is_en = ('Please chart a Knowledge Map' in text
                     or 'Please expand the fog node' in text
                     or 'Approved to proceed continuously' in text)

            areas = cached_state.get('workspace_projects') or []
            area_id = areas[0]['area_id'] if areas else None
            project_name = areas[0]['name'] if areas else 'E2E Project'
            project_root = areas[0]['root'] if areas else ''
            fmap = cached_state.get('focused_map') or {}
            reusable = cached_state.get('reusable_workers') or []

            expand_m = re.search(r'map expand-fog (\S+) --rev (\d+) --fog ([a-zA-Z0-9_-]+)', intent_sec)
            chart_m = re.search(r'map create --wish ([a-zA-Z0-9_-]+)', intent_sec)
            approve_m = 'ApproveMap' in intent_sec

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
            elif chart_m:
                wish_id = chart_m.group(1)
                emit_plan(sid, [
                    {'status':'in_progress','content':'Search workspace & chart Knowledge Map' if is_en else '检索项目并拆解知识地图'}
                ])
                # 实测 Search 权限在项目根目录放行，不因路径字段遗漏首次失败。
                if project_root:
                    search_ok = req_perm(sid, {'name':'Search','kind':'search','rawInput':{'root':project_root,'query':'README'}})
                    record('search_perm.jsonl', {'root': project_root, 'allowed': search_ok})
                emit_tool(sid, 'tc-chart-1', 'Search', {'root': project_root or '.'}, delay=0.16)
                payload = {
                    'destination_summary': 'Ship Knowledge Map V2' if is_en else '完成知识地图 V2 验收上线',
                    'notes': 'Charted by workspace Staff' if is_en else '由工作空间常驻幕僚自动拆解',
                    'area_id': project_name,
                    'nodes': [
                        {'id':'n_research','title':'Audit codebase' if is_en else '调研现有实现','question_or_goal':'Map boundaries & dependencies' if is_en else '梳理模块边界与依赖','category':'research','actor':'ai','area_id':project_name,'blocked_by':[]},
                        {'id':'n_proto','title':'Build prototype' if is_en else '实现核心原型','question_or_goal':'Implement core flow & tests' if is_en else '按调研结果落地原型与校验','category':'prototype','actor':'ai','area_id':project_name,'blocked_by':['n_research']},
                        {'id':'n_design','title':'Approve protocol' if is_en else '拍板接口方案','question_or_goal':'Confirm schema & interaction gate' if is_en else '确认协议与核心交互决策后继续','category':'grilling','actor':'hitl','area_id':project_name,'blocked_by':['n_proto']},
                        {'id':'n_fog','title':'TBD: migration' if is_en else '待定：迁移细节','question_or_goal':'Expand once audit completes' if is_en else '待调研后展开具体迁移步骤','category':'fog','actor':'ai','area_id':project_name,'blocked_by':['n_research']},
                        {'id':'n_exec','title':'Implement core' if is_en else '实现核心代码','question_or_goal':'Deliver code & unit tests' if is_en else '按方案落地并补齐单测','category':'execution','actor':'ai','area_id':project_name,'blocked_by':['n_design','n_fog']},
                        {'id':'dest','title':'Ship & verify' if is_en else '验收上线','question_or_goal':'Pass all checks & visual QA' if is_en else '通过全部检查并最终验收','category':'destination','actor':'hitl','area_id':project_name,'blocked_by':['n_exec']}
                    ]
                }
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
                    {'status':'completed','content':'Search workspace & chart Knowledge Map' if is_en else '检索项目并拆解知识地图'}
                ])
                chunks = (
                    ['Knowledge Map is ready. Review the AI vs Human steps and approve below to start continuous execution.']
                    if is_en else
                    ['已为你拆解知识地图并清晰标出 **⚡ AI 自动执行** 与 **👤 人工决策/验收** 节点。确认下方决策卡并选择智能体后，我将持续自动推进所有 AI 任务。']
                )
            elif approve_m or (fmap and fmap.get('execution_approved')):
                map_id = fmap.get('id')
                rev = int(fmap.get('revision') or 1)
                default_agent = fmap.get('default_agent') or 'claude'
                nodes = fmap.get('nodes') or []
                pending_review = [n for n in nodes if n.get('status') == 'running' and n.get('worker_state') == 'finished_pending_review']
                for n in pending_review:
                    done_summary = 'Worker delivered and verified' if is_en else 'Worker 已交付并通过验收'
                    res = run_cmd(sid, [cached_bin, 'brain', 'map', 'set-node-status', map_id, '--rev', str(rev), '--node', n['id'], '--status', 'done', '--summary', done_summary])
                    if res and res.returncode == 0:
                        parsed = unwrap_brain_output(res.stdout)
                        rev = int(parsed.get('revision', rev + 1))
                        n['status'] = 'done'
                # 刷新内存里依赖就绪态，直接自动续推下一个 AI 节点（复用空闲 Worker！）。
                done_ids = {n['id'] for n in nodes if n.get('status') == 'done'}
                ready_ai = [
                    n for n in nodes
                    if n.get('actor') == 'ai'
                    and n.get('category') not in ('fog', 'destination')
                    and n.get('status') in ('ready', 'pending')
                    and all(dep in done_ids for dep in (n.get('blocked_by') or []))
                    and n['id'] not in done_ids
                ]
                if ready_ai:
                    nxt = ready_ai[0]
                    prompt_txt = (
                        f"Execute step {nxt['title']}: complete and summarize result"
                        if is_en else
                        f"执行节点 {nxt['title']}：请完成并输出结论"
                    )
                    why_txt = (
                        'Goal approved for continuous execution; auto-dispatching next ready AI node'
                        if is_en else
                        '目标已授权持续推进，自动派发下一就绪 AI 节点'
                    )
                    argv = [
                        cached_bin, 'brain', 'task', 'assign', default_agent,
                        '--project', project_name,
                        '--map', map_id,
                        '--node', nxt['id'],
                        '--title', nxt['title'],
                        '--prompt', prompt_txt,
                        '--why', why_txt,
                    ]
                    if reusable:
                        argv += ['--worker', reusable[0]['dispatch_id']]
                    run_cmd(sid, argv)
                    chunks = (
                        [f"Auto-dispatched AI step **{nxt['title']}** (reusing idle worker when available)."]
                        if is_en else
                        [f"已自动推进 AI 节点 **「{nxt['title']}」**，完成后将自动继续下一步，无需逐步确认。"]
                    )
                else:
                    chunks = (
                        ['AI steps up to this gate are done. Waiting for your decision on the human checkpoint card below.']
                        if is_en else
                        ['前置 AI 任务已全部完成并自动验收，现已抵达 **👤 人工决策关卡（拍板接口方案）**，请在下方决策卡拍板，确认后我将继续推进后续任务。']
                    )

            stream_reply(sid, chunks, delay=0.10)
            send({'jsonrpc':'2.0','id':mid,'result':{'stopReason':'end_turn'}})
        elif mid is not None:
            send({'jsonrpc':'2.0','id':mid,'result':{}})
    """#
}
