import Foundation
import E2EKit

/// 工作空间常驻幕僚输入栏模型/推理强度双上弹菜单 E2E 夹具：
/// 提供脚本化 `opencode` ACP 适配器，真实按模型返回 4 档 / 2 档 / 0 档强度能力及超长模型名，
/// 并支持通过 `empty_catalog.flag` 切换空能力目录用于验收空态。
public enum StaffComposerModelFixture {
    public static func install() throws -> URL {
        let root = URL(fileURLWithPath: "/private/tmp", isDirectory: true)
            .appendingPathComponent("norma-staff-model-menu-\(UUID().uuidString)", isDirectory: true)
        for directory in ["bin", "adapters/node_modules/.bin"] {
            try FileManager.default.createDirectory(
                at: root.appendingPathComponent(directory),
                withIntermediateDirectories: true
            )
        }
        let cfg = #"{"enabled":true,"backend":"opencode","strategy":"auto","speak":false,"summary":"off","autonomy":{"assign_followups":false,"staff_auto_dispatch":false}}"#
        try Data(cfg.utf8).write(to: root.appendingPathComponent("config.json"))
        try Data("export PATH=\"\(root.path)/bin:$PATH\"\n".utf8)
            .write(to: root.appendingPathComponent(".zshrc"))
        let adapter = root.appendingPathComponent("adapters/node_modules/.bin/opencode")
        try Data(adapterScript.utf8).write(to: adapter)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: adapter.path)
        return root
    }

    public static func setEmptyCatalog(_ root: URL, empty: Bool) throws {
        let flag = root.appendingPathComponent("empty_catalog.flag")
        if empty {
            try Data("1".utf8).write(to: flag)
        } else if FileManager.default.fileExists(atPath: flag.path) {
            try FileManager.default.removeItem(at: flag)
        }
    }

    public static func workspacePreferences(_ root: URL) -> [String: Any]? {
        let wsRoot = root.appendingPathComponent("workspaces")
        let files = FileManager.default
            .enumerator(at: wsRoot, includingPropertiesForKeys: nil)?
            .allObjects as? [URL] ?? []
        guard let url = files.first(where: { $0.lastPathComponent == "staff_preferences.json" }),
              let data = try? Data(contentsOf: url),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return nil
        }
        return obj
    }

    static let adapterScript = #"""
    #!/usr/bin/env python3
    import json, os, sys, time

    if len(sys.argv) > 1 and sys.argv[1] == '--version':
        print('opencode v2.5.0', flush=True)
        sys.exit(0)

    root = os.environ['NORMA_BRAIN_DIR']

    def send(val):
        print(json.dumps(val, ensure_ascii=False), flush=True)

    def read():
        line = sys.stdin.readline()
        if not line:
            sys.exit(0)
        return json.loads(line)

    MODEL_OPTIONS = [
        {'value': 'gpt-5.4', 'name': 'GPT-5.4'},
        {
            'value': 'gpt-5.4-long-preview',
            'name': 'GPT-5.4 Ultra Extended Reasoning Preview With Long Descriptive Name For Multi-Line Wrap',
        },
        {'value': 'gpt-fast-no-effort', 'name': 'GPT Fast Instant'},
    ]

    EFFORTS_4 = [
        {'value': 'low', 'name': 'Low'},
        {'value': 'medium', 'name': 'Medium'},
        {'value': 'high', 'name': 'High'},
        {'value': 'xhigh', 'name': 'Extra High'},
    ]

    EFFORTS_2 = [
        {'value': 'low', 'name': 'Low'},
        {'value': 'medium', 'name': 'Medium'},
    ]

    def config_for(model_id):
        model_opt = {
            'id': 'model',
            'category': 'model',
            'name': 'Model',
            'type': 'select',
            'currentValue': model_id,
            'options': MODEL_OPTIONS,
        }
        if model_id == 'gpt-fast-no-effort':
            return [model_opt]
        efforts = EFFORTS_2 if model_id == 'gpt-5.4-long-preview' else EFFORTS_4
        effort_opt = {
            'id': 'reasoning_effort',
            'category': 'thought_level',
            'name': 'Reasoning Effort',
            'type': 'select',
            'currentValue': 'medium',
            'options': efforts,
        }
        return [model_opt, effort_opt]

    def is_empty_mode():
        return os.path.exists(os.path.join(root, 'empty_catalog.flag'))

    current_model = 'gpt-5.4'

    while True:
        msg = read()
        method, mid = msg.get('method'), msg.get('id')
        if method == 'initialize':
            send({'jsonrpc': '2.0', 'id': mid, 'result': {'protocolVersion': 1, 'agentCapabilities': {}}})
        elif method == 'session/new':
            if is_empty_mode():
                send({'jsonrpc': '2.0', 'id': mid, 'result': {'sessionId': 'empty-1', 'configOptions': []}})
            else:
                current_model = 'gpt-5.4'
                send({'jsonrpc': '2.0', 'id': mid, 'result': {
                    'sessionId': 'codex-model-menu-1',
                    'configOptions': config_for(current_model),
                }})
        elif method == 'session/set_config_option':
            params = msg.get('params') or {}
            cid = params.get('configId')
            val = params.get('value')
            if cid == 'model' and val:
                current_model = val
            if is_empty_mode():
                send({'jsonrpc': '2.0', 'id': mid, 'result': {'configOptions': []}})
            else:
                send({'jsonrpc': '2.0', 'id': mid, 'result': {'configOptions': config_for(current_model)}})
        elif method in ('session/set_mode', 'session/set_model'):
            send({'jsonrpc': '2.0', 'id': mid, 'result': {}})
        elif method == 'session/prompt':
            sid = msg['params']['sessionId']
            # 仅在图片场景的第二轮暂停，让真实应用接收排队消息和停止操作。
            if os.path.exists(os.path.join(root, 'hold-reply')):
                with open(os.path.join(root, 'waiting'), 'w') as marker:
                    marker.write(sid)
                while True:
                    event = read()
                    if event.get('method') == 'session/cancel' and event['params']['sessionId'] == sid:
                        send({'jsonrpc': '2.0', 'id': mid, 'result': {'stopReason': 'cancelled'}})
                        break
                continue
            reply = '已收到任务上下文，随时可调整模型与推理强度。'
            send({'jsonrpc': '2.0', 'method': 'session/update', 'params': {
                'sessionId': sid,
                'update': {'sessionUpdate': 'agent_message_chunk', 'content': {'type': 'text', 'text': reply}},
            }})
            time.sleep(0.08)
            send({'jsonrpc': '2.0', 'id': mid, 'result': {'stopReason': 'end_turn'}})
        elif mid is not None:
            send({'jsonrpc': '2.0', 'id': mid, 'result': {}})
    """#
}
