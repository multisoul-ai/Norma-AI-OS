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
    import json, os, re, shlex, subprocess, sys

    root = os.environ['NORMA_BRAIN_DIR']
    ws_id = os.environ.get('NORMA_WORKSPACE_ID', '')

    def send(val):
        print(json.dumps(val), flush=True)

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
            reply = '收到，已在当前工作空间单会话中同步更新。'

            intent_sec = text.split('## 本轮操作意图', 1)[1] if '## 本轮操作意图' in text else text
            is_en = 'Please chart a Knowledge Map' in text or 'Please expand the fog node' in text
            expand_m = re.search(r'map expand-fog (\S+) --rev (\d+) --fog ([a-zA-Z0-9_-]+)', intent_sec)
            chart_m = re.search(r'map create --wish ([a-zA-Z0-9_-]+)', intent_sec)

            areas = cached_state.get('workspace_projects') or []
            area_id = areas[0]['area_id'] if areas else None

            if expand_m:
                map_id, rev_s, fog_id = expand_m.group(1), expand_m.group(2), expand_m.group(3)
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
                reply = 'Expanded the fog node into two concrete steps.' if is_en else '已拨开迷雾节点，拆解出「验证边界方案」与「确认验收清单」两个具体步骤。'
            elif chart_m:
                wish_id = chart_m.group(1)
                payload = {
                    'destination_summary': 'Ship Knowledge Map V2' if is_en else '完成跨项目重构并验收上线',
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
                reply = 'Knowledge Map created with research, decision, fog, and destination nodes.' if is_en else '已为你的愿望建立知识地图，包含调研、待拍板、战争迷雾与收敛终点，右侧已实时更新。'

            send({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':sid,'update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':reply}}}})
            send({'jsonrpc':'2.0','id':mid,'result':{'stopReason':'end_turn'}})
        elif mid is not None:
            send({'jsonrpc':'2.0','id':mid,'result':{}})
    """#
}
