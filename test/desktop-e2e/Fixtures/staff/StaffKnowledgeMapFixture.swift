import Foundation
import E2EKit

/// 工作空间常驻幕僚知识地图 E2E 夹具：提供脚本化 ACP 适配器，真实执行 `norma brain map create/expand-fog` CLI。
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
        let cfg = #"{"enabled":true,"backend":"claude","strategy":"speed","speak":false,"summary":"off","autonomy":{"assign_followups":false,"staff_auto_dispatch":true}}"#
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

    static let adapterScript = #"""
    #!/usr/bin/env python3
    import json, os, re, shlex, subprocess, sys, time

    root = os.environ['NORMA_BRAIN_DIR']
    ws_id = os.environ.get('NORMA_WORKSPACE_ID', '')

    def send(val):
        print(json.dumps(val), flush=True)

    def emit_plan(sid, entries):
        send({'jsonrpc':'2.0','method':'session/update','params':{
            'sessionId':sid,'update':{'sessionUpdate':'plan','entries':entries}}})

    def emit_tool(sid, tid, title, raw_input, status='completed', delay=0.18):
        send({'jsonrpc':'2.0','method':'session/update','params':{
            'sessionId':sid,'update':{'sessionUpdate':'tool_call','toolCallId':tid,'title':title,'rawInput':raw_input}}})
        time.sleep(delay)
        send({'jsonrpc':'2.0','method':'session/update','params':{
            'sessionId':sid,'update':{'sessionUpdate':'tool_call_update','toolCallId':tid,'status':status}}})

    def stream_reply(sid, chunks, delay=0.14):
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
    def run_cmd(sid, argv):
        global counter
        counter += 1
        cmd = shlex.join(argv)
        send({'jsonrpc':'2.0','id':counter,'method':'session/request_permission','params':{
            'sessionId':sid,
            'toolCall':{'toolCallId':str(counter),'name':'Bash','kind':'execute','rawInput':{'command':cmd}},
            'options':[{'optionId':'yes','kind':'allow_once'},{'optionId':'no','kind':'reject_once'}]}})
        while True:
            ans = read()
            if ans.get('id') == counter:
                break
        allowed = ans.get('result',{}).get('outcome',{}).get('optionId') == 'yes'
        record('commands.jsonl', {'argv': argv, 'allowed': allowed})
        if not allowed:
            return None
        res = subprocess.run(argv, capture_output=True, text=True, timeout=30)
        record('results.jsonl', {'argv': argv, 'code': res.returncode, 'out': res.stdout, 'err': res.stderr})
        return res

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
            is_en = 'Please chart a Knowledge Map' in text or 'Please expand the fog node' in text
            chunks = [
                '收到，已完成当前工作空间扫描，关键风险与推进建议如下：\n\n',
                '1. **norma-ios（阻塞中）**：离线并发冲突策略尚待拍板，建议优先采用 **LWW + 冲突保留副本**，避免静默覆盖。\n',
                '2. **Norma-AI-OS（执行中）**：`worker-mac-sync` 正在落地增量同步，预计完成后直接解锁灰度发布。\n',
                '3. **agent-demo（前沿就绪）**：弱网回放模拟器已就绪，可立即并行派发验证。'
            ] if not is_en else [
                'Workspace scan complete. Current blockers and next steps:\n\n',
                '1. **norma-ios (Waiting HITL)**: Confirm offline conflict strategy first.\n',
                '2. **Norma-AI-OS (Running)**: `worker-mac-sync` is implementing incremental sync.'
            ]
            expand_m = re.search(r'map expand-fog (\S+) --rev (\d+) --fog ([a-zA-Z0-9_-]+)', intent_sec)
            chart_m = re.search(r'map create --wish ([a-zA-Z0-9_-]+)', intent_sec)

            areas = cached_state.get('workspace_projects') or []
            area_id = areas[0]['area_id'] if areas else None

            if expand_m:
                map_id, rev_s, fog_id = expand_m.group(1), expand_m.group(2), expand_m.group(3)
                emit_plan(sid, [
                    {'status':'in_progress','content':'Inspect fog node constraints' if is_en else '核对迷雾节点上下文与上下游依赖'},
                    {'status':'pending','content':'Expand into concrete steps' if is_en else '拆解可执行子步骤并原子更新知识地图'}
                ])
                emit_tool(sid, 'tc-fog-1', 'Read', {'file_path':'docs/adr/0026-sync-boundaries.md'}, delay=0.22)
                payload = {
                    'nodes': [
                        {'id':'n_fog_a','title':'Verify edge cases' if is_en else '验证边界方案','question_or_goal':'Validate invariants & state transitions' if is_en else '补齐边界校验与状态流转','category':'execution','actor':'ai','area_id':area_id,'blocked_by':[]},
                        {'id':'n_fog_b','title':'Review checklist' if is_en else '确认验收清单','question_or_goal':'Manual review of core interactions' if is_en else '人工核对核心交互路径','category':'grilling','actor':'hitl','area_id':area_id,'blocked_by':['n_fog_a']}
                    ],
                    'exit_node_ids': ['n_fog_b'],
                    'resolution_summary': 'Expanded fog into validation & checklist steps' if is_en else '已将迷雾拆解为边界校验与验收清单两步'
                }
                tmp = os.path.join(os.getcwd(), '.tmp-expand.json')
                with open(tmp, 'w') as f:
                    json.dump(payload, f, ensure_ascii=False)
                run_cmd(sid, [cached_bin, 'brain', 'map', 'expand-fog', map_id, '--rev', rev_s, '--fog', fog_id, '--json-file', tmp])
                emit_plan(sid, [
                    {'status':'completed','content':'Inspect fog node constraints' if is_en else '核对迷雾节点上下文与上下游依赖'},
                    {'status':'completed','content':'Expand into concrete steps' if is_en else '拆解可执行子步骤并原子更新知识地图'}
                ])
                chunks = (
                    ['Expanded the fog node into two concrete steps:\n\n', '- **Verify edge cases** (AI execution)\n', '- **Review checklist** (HITL sign-off)']
                    if is_en else
                    ['已拨开战争迷雾，并将未知环节原子展开为两步：\n\n', '- **验证边界方案**（AI 执行）：补齐状态流转与回滚单测\n', '- **确认验收清单**（待我拍板）：人工核对关键路径与视觉细节']
                )
            elif chart_m:
                wish_id = chart_m.group(1)
                emit_plan(sid, [
                    {'status':'in_progress','content':'Audit workspace projects & dependencies' if is_en else '梳理工作空间项目边界与模块依赖'},
                    {'status':'pending','content':'Chart Wayfinder Knowledge Map DAG' if is_en else '拆解调研、拍板、迷雾与终点收敛路径'}
                ])
                emit_tool(sid, 'tc-chart-1', 'Read', {'file_path':'crates/app/src/app/staff/view.rs'}, delay=0.22)
                emit_tool(sid, 'tc-chart-2', 'Grep', {'path':'crates/brain/src/knowledge_map'}, delay=0.20)
                payload = {
                    'destination_summary': 'Ship Knowledge Map V2' if is_en else '完成知识地图 V2 验收上线',
                    'notes': 'Charted by workspace Staff' if is_en else '由工作空间常驻幕僚自动拆解',
                    'area_id': area_id,
                    'nodes': [
                        {'id':'n_research','title':'Audit codebase' if is_en else '调研现有实现','question_or_goal':'Map boundaries & dependencies' if is_en else '梳理模块边界与依赖','category':'research','actor':'ai','area_id':area_id,'blocked_by':[]},
                        {'id':'n_design','title':'Approve protocol' if is_en else '拍板接口方案','question_or_goal':'Confirm schema & state machine' if is_en else '确认协议与状态机约束','category':'grilling','actor':'hitl','area_id':area_id,'blocked_by':['n_research']},
                        {'id':'n_fog','title':'TBD: migration' if is_en else '待定：迁移细节','question_or_goal':'Expand once audit completes' if is_en else '待调研后展开具体迁移步骤','category':'fog','actor':'ai','area_id':area_id,'blocked_by':['n_research']},
                        {'id':'n_exec','title':'Implement core' if is_en else '实现核心代码','question_or_goal':'Deliver code & unit tests' if is_en else '按方案落地并补齐单测','category':'execution','actor':'ai','area_id':area_id,'blocked_by':['n_design','n_fog']},
                        {'id':'dest','title':'Ship & verify' if is_en else '验收上线','question_or_goal':'Pass all checks & visual QA' if is_en else '通过全部检查并交付','category':'destination','actor':'hitl','area_id':area_id,'blocked_by':['n_exec']}
                    ]
                }
                tmp = os.path.join(os.getcwd(), '.tmp-chart.json')
                with open(tmp, 'w') as f:
                    json.dump(payload, f, ensure_ascii=False)
                run_cmd(sid, [cached_bin, 'brain', 'map', 'create', '--wish', wish_id, '--json-file', tmp])
                emit_plan(sid, [
                    {'status':'completed','content':'Audit workspace projects & dependencies' if is_en else '梳理工作空间项目边界与模块依赖'},
                    {'status':'completed','content':'Chart Wayfinder Knowledge Map DAG' if is_en else '拆解调研、拍板、迷雾与终点收敛路径'}
                ])
                chunks = (
                    ['Knowledge Map created with research, decision, fog, and destination nodes.\n\n', 'Click any node on the right panel to inspect dependencies or expand the fog.']
                    if is_en else
                    ['已为你的愿望建立知识地图（**rev 1**），包含：\n\n', '- **前沿就绪**：调研现有实现\n', '- **待拍板 & 战争迷雾**：拍板接口方案、待定：迁移细节\n', '- **最终目标**：验收上线（★ 终点锚卡）\n\n', '右侧知识地图已实时更新，点击上方胶囊或任意节点即可定位详情。']
                )
            else:
                emit_plan(sid, [
                    {'status':'in_progress','content':'Scan active workspace goals' if is_en else '聚合多项目实时进展与阻塞点'},
                    {'status':'pending','content':'Synthesize prioritized recommendations' if is_en else '整理优先级建议'}
                ])
                emit_tool(sid, 'tc-chat-1', 'Read', {'file_path':'workspaces/maps/map-sync.json'}, delay=0.22)
                emit_plan(sid, [
                    {'status':'completed','content':'Scan active workspace goals' if is_en else '聚合多项目实时进展与阻塞点'},
                    {'status':'completed','content':'Synthesize prioritized recommendations' if is_en else '整理优先级建议'}
                ])

            stream_reply(sid, chunks, delay=0.14)
            send({'jsonrpc':'2.0','id':mid,'result':{'stopReason':'end_turn'}})
        elif mid is not None:
            send({'jsonrpc':'2.0','id':mid,'result':{}})
    """#
}
