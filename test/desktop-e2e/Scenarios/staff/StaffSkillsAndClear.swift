import AppKit
import E2EKit
import Fixtures
import Foundation

/// 幕僚输入框 `/` 技能菜单选择与调用、普通聊天隔离、不存在技能提示、`/clear` 确认清空与重启隔离验收。
@MainActor
public enum StaffSkillsAndClear {
    public nonisolated static let name = "staff-skills-and-clear"
    public nonisolated static let englishName = "staff-skills-and-clear-en"

    public static func run(_ session: Session, english: Bool = false) async throws {
        try await StaffComposer.withProject(
            session,
            english: english,
            name: "Skills Clear WS",
            projectName: "Skills Project"
        ) { app in
            let previousSkillsEnv = ProcessInfo.processInfo.environment["NORMA_STAFF_SKILLS_DIRS"]
            // 技能根目录与带项目技能的工程目录必须放在 NORMA_BRAIN_DIR(app.root) 之外，避免被防越权边界过滤。
            let externalSandbox = URL(fileURLWithPath: "/private/tmp", isDirectory: true)
                .appendingPathComponent("norma-staff-skills-\(UUID().uuidString)", isDirectory: true)
            let skillsDir = externalSandbox.appendingPathComponent("isolated-skills", isDirectory: true)
            let auditProjectDir = externalSandbox.appendingPathComponent("AuditProject", isDirectory: true)
            try FileManager.default.createDirectory(at: auditProjectDir, withIntermediateDirectories: true)
            setenv("NORMA_STAFF_SKILLS_DIRS", skillsDir.path, 1)
            defer {
                if let prev = previousSkillsEnv {
                    setenv("NORMA_STAFF_SKILLS_DIRS", prev, 1)
                } else {
                    unsetenv("NORMA_STAFF_SKILLS_DIRS")
                }
                try? FileManager.default.removeItem(at: externalSandbox)
            }

            try Catalog.seedArea(
                database: try session.databaseURL(),
                workspaceName: "Skills Clear WS",
                root: auditProjectDir,
                displayName: "Audit Project"
            )
            try installSkills(globalDir: skillsDir, projectRoot: auditProjectDir.path)
            try installPromptRecordingAdapter(root: app.root)
            try seedInitialWorkspaceState(app: app, english: english)

            let promptLog = app.root.appendingPathComponent("prompts.log.jsonl")
            let editorHint = english
                ? "点击底部幕僚消息输入框（位于发送按钮左上方空白输入区）"
                : "点击底部幕僚消息输入框（位于发送按钮左上方空白输入区）"

            try await session.step("打开幕僚工作区，输入 `/` 展开技能与 `/clear` 菜单") {
                try await app.open()
                try await app.wait("预置历史消息已加载") {
                    !(try app.users()).isEmpty
                }
                try await session.visualClick(editorHint)
                try await session.type("/")
                try await Task.sleep(nanoseconds: 500_000_000)
                try session.save(try await session.visualCheck([
                    VisualCriterion(
                        id: "slash-menu-visible",
                        text: "输入框上方弹出不透明的技能与命令菜单，可见 /clear、/demo-polish 和 /demo-audit（无透字），菜单上方/外侧可见旧对话历史与摘要，左侧愿望和右侧面板均可见。"
                    )
                ]), "01-slash-menu.png")
                return "斜杠菜单正常展开并列出 /clear 与已安装技能"
            }

            try await session.step("选中 demo-polish 技能发送任务，再发普通聊天对比上下文") {
                try await session.type("pol")
                try await Task.sleep(nanoseconds: 250_000_000)
                try await session.visualClick("点击斜杠菜单中的 /demo-polish 选项")
                try await Task.sleep(nanoseconds: 250_000_000)
                let skillAsk = english ? "Polish button" : "优化按钮"
                try await session.type(skillAsk)
                try await session.shortcut(key: 36, modifiers: [])
                try await app.wait("技能回合完成") {
                    let r = try app.replies()
                    return r.count >= 2 && r.last == "Done"
                }

                let plainAsk = english ? "Plain chat question" : "普通聊天问题"
                try await session.visualClick(editorHint)
                try await session.type(plainAsk)
                try await session.shortcut(key: 36, modifiers: [])
                try await app.wait("普通聊天回合完成") {
                    let r = try app.replies()
                    return r.count >= 3 && r.last == "Done"
                }

                let prompts = try readRecordedPrompts(promptLog)
                guard prompts.count >= 2 else {
                    throw E2EError.product("预期记录至少 2 轮 prompt，实际 \(prompts.count)")
                }
                guard prompts[0].contains("SKILL_BODY_POLISH_E2E") else {
                    throw E2EError.product("技能调用轮次 prompt 缺少 demo-polish 的 SKILL.md 正文")
                }
                guard !prompts[1].contains("SKILL_BODY_POLISH_E2E") else {
                    throw E2EError.product("普通聊天轮次 prompt 不得泄漏上一轮技能正文")
                }
                try session.save(try await session.visualCheck([
                    VisualCriterion(
                        id: "skill-and-plain-replies",
                        text: "中栏先显示带 /demo-polish 的用户消息和技能执行回复，随后显示普通聊天消息和普通回复，输入框已清空。"
                    )
                ]), "02-skill-and-plain.png")
                return "技能调用注入了 SKILL.md 正文，普通聊天恢复干净"
            }

            try await session.step("调用不存在的技能 `/missing-skill` 显示明确不可用提示") {
                try await session.visualClick(editorHint)
                let badSkill = english ? "/missing-skill check" : "/missing-skill 检查"
                try await session.type(badSkill)
                try await session.shortcut(key: 36, modifiers: [])
                try await Task.sleep(nanoseconds: 500_000_000)
                let usersNow = try app.users()
                guard !usersNow.contains(where: { $0.contains("missing-skill") }) else {
                    throw E2EError.product("不存在的技能不得写入对话消息日志")
                }
                try session.save(try await session.visualCheck([
                    VisualCriterion(
                        id: "missing-skill-error",
                        text: "输入框上方显示明确的技能未找到/不可用红色错误提示条，且输入框内仍保留 /missing-skill 草稿未丢失。"
                    )
                ]), "03-missing-skill-error.png")
                // 清空草稿以继续测 /clear
                try await session.visualClick(editorHint)
                try await session.shortcut(key: 0, modifiers: [0x37]) // Cmd+A
                try await session.shortcut(key: 51, modifiers: []) // Backspace
                return "不存在技能给出明确提示且未落盘脏消息"
            }

            try await session.step("输入 `/clear` 弹出确认框，先取消验证保留，再确认清空当前对话") {
                try await session.type("/clear")
                try await Task.sleep(nanoseconds: 250_000_000)
                try await session.shortcut(key: 36, modifiers: [])
                try await Task.sleep(nanoseconds: 300_000_000)
                try session.save(try await session.visualCheck([
                    VisualCriterion(
                        id: "clear-modal-open",
                        text: "界面中央显示清空对话确认弹窗，明确说明清除当前会话消息与摘要、保留愿望/任务计划/Worker，底部有取消按钮和红色确认清空按钮。"
                    )
                ]), "04-clear-confirm-modal.png")

                let cancelBtn = english ? "点击确认弹窗中的 Cancel 取消按钮" : "点击确认弹窗中的取消按钮"
                try await session.visualClick(cancelBtn)
                try await Task.sleep(nanoseconds: 250_000_000)
                guard (try app.users()).count >= 3 else {
                    throw E2EError.product("取消清空后必须保留原有全部对话消息")
                }

                try await session.visualClick(editorHint)
                try await session.shortcut(key: 36, modifiers: [])
                try await Task.sleep(nanoseconds: 300_000_000)
                let confirmBtn = english
                    ? "点击确认弹窗中的 Clear Conversation 红色确认按钮"
                    : "点击确认弹窗中的确认清空红色按钮"
                try await session.visualClick(confirmBtn)
                try await app.wait("磁盘消息分段已清空") {
                    try app.records().isEmpty
                }
                try await Task.sleep(nanoseconds: 300_000_000)
                try session.save(try await session.visualCheck([
                    VisualCriterion(
                        id: "cleared-empty-chat-tasks-kept",
                        text: "中栏已清空所有旧消息和 Worker 回报卡片并显示空白欢迎态，左侧愿望清单中的 Keep Wish 愿望和右侧任务计划均完整保留。"
                    )
                ]), "05-after-clear.png")
                return "取消时完整保留对话，确认后清空当前对话并保留任务与计划"
            }

            try await session.step("重启隔离应用验证旧消息与旧摘要不恢复，新对话从空白上下文开始") {
                session.stop()
                try await app.open()
                try await Task.sleep(nanoseconds: 500_000_000)
                guard try app.records().isEmpty else {
                    throw E2EError.product("重启后不得恢复已清空的旧消息")
                }
                try session.save(try await session.visualCheck([
                    VisualCriterion(
                        id: "restart-stays-cleared",
                        text: "重启后中栏依然保持空白欢迎态，无任何旧对话或旧记忆摘要胶囊，左侧愿望与右侧任务计划仍在。"
                    )
                ]), "06-after-restart.png")

                let freshMsg = english ? "Fresh start check" : "全新空白上下文测试"
                try await session.visualClick(editorHint)
                try await session.type(freshMsg)
                try await session.shortcut(key: 36, modifiers: [])
                try await app.wait("清空后新对话回复完成") { try app.replies().count == 1 }

                let prompts = try readRecordedPrompts(promptLog)
                guard let lastPrompt = prompts.last else {
                    throw E2EError.product("未记录到重启后的新对话 prompt")
                }
                guard lastPrompt.contains(freshMsg),
                      !lastPrompt.contains("LEGACY_OLD_USER_MSG"),
                      !lastPrompt.contains("LEGACY_SUMMARY_MUST_BE_WIPED") else {
                    throw E2EError.product("清空后新一轮 prompt 不得包含旧对话或旧摘要")
                }
                return "重启后旧消息未恢复，新一轮对话从空白上下文正常完成"
            }
        }
    }

    private static func installSkills(globalDir: URL, projectRoot: String) throws {
        let polishDir = globalDir.appendingPathComponent("demo-polish")
        try FileManager.default.createDirectory(at: polishDir, withIntermediateDirectories: true)
        let polishMd = """
        ---
        name: demo-polish
        description: Polish UI details and visual contrast
        ---
        # Demo Polish
        SKILL_BODY_POLISH_E2E: Apply polish guidelines carefully.
        """
        try Data(polishMd.utf8).write(to: polishDir.appendingPathComponent("SKILL.md"))

        let auditDir = URL(fileURLWithPath: projectRoot)
            .appendingPathComponent(".agents/skills/demo-audit")
        try FileManager.default.createDirectory(at: auditDir, withIntermediateDirectories: true)
        let auditMd = """
        ---
        name: demo-audit
        description: Audit project risks and regressions
        ---
        # Demo Audit
        SKILL_BODY_AUDIT_E2E: Inspect edge cases.
        """
        try Data(auditMd.utf8).write(to: auditDir.appendingPathComponent("SKILL.md"))
    }

    private static func installPromptRecordingAdapter(root: URL) throws {
        let adapter = root.appendingPathComponent("adapters/node_modules/.bin/opencode")
        let script = #"""
        #!/usr/bin/env python3
        import json, os, sys, time

        if len(sys.argv) > 1 and sys.argv[1] == '--version':
            print('opencode v2.5.0', flush=True)
            sys.exit(0)

        root = os.environ['NORMA_BRAIN_DIR']
        log_path = os.path.join(root, 'prompts.log.jsonl')

        def send(val):
            print(json.dumps(val, ensure_ascii=False), flush=True)

        def read():
            line = sys.stdin.readline()
            if not line:
                sys.exit(0)
            return json.loads(line)

        while True:
            msg = read()
            method, mid = msg.get('method'), msg.get('id')
            if method == 'initialize':
                send({'jsonrpc': '2.0', 'id': mid, 'result': {'protocolVersion': 1, 'agentCapabilities': {}}})
            elif method == 'session/new':
                send({'jsonrpc': '2.0', 'id': mid, 'result': {'sessionId': 'skills-e2e-1', 'configOptions': []}})
            elif method in ('session/set_mode', 'session/set_model', 'session/set_config_option'):
                send({'jsonrpc': '2.0', 'id': mid, 'result': {}})
            elif method == 'session/prompt':
                params = msg.get('params') or {}
                sid = params['sessionId']
                blocks = params.get('prompt') or []
                text = '\n'.join(b.get('text', '') for b in blocks if isinstance(b, dict))
                with open(log_path, 'a', encoding='utf-8') as f:
                    f.write(json.dumps({'prompt': text}, ensure_ascii=False) + '\n')
                if 'SKILL_BODY_POLISH_E2E' in text:
                    reply = '已按技能 demo-polish 处理请求。'
                else:
                    reply = '已收到普通对话请求。'
                send({'jsonrpc': '2.0', 'method': 'session/update', 'params': {
                    'sessionId': sid,
                    'update': {'sessionUpdate': 'agent_message_chunk', 'content': {'type': 'text', 'text': reply}},
                }})
                time.sleep(0.05)
                send({'jsonrpc': '2.0', 'id': mid, 'result': {'stopReason': 'end_turn'}})
            elif mid is not None:
                send({'jsonrpc': '2.0', 'id': mid, 'result': {}})
        """#
        try Data(script.utf8).write(to: adapter)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: adapter.path)
    }

    private static func seedInitialWorkspaceState(app: StaffComposer, english: Bool) throws {
        try FileManager.default.createDirectory(
            at: app.workspace.appendingPathComponent("maps"),
            withIntermediateDirectories: true
        )
        let session: [String: Any] = [
            "session_id": "seed-sess-001",
            "desktop_workspace_id": app.area.workspaceId,
            "acp_session_id": NSNull(),
            "memory_summary": "LEGACY_SUMMARY_MUST_BE_WIPED",
            "summary_watermark_seq": 3,
            "prompt_cursor_seq": 0,
            "last_message_seq": 3,
            "segment_index": 0,
            "round": 2,
            "active_proposals": [],
            "active_workers": [],
            "active_questions": [],
            "policy_overrides": [],
            "updated_at_ms": 1_790_000_000_000 as Int64,
        ]
        try Data(JSONSerialization.data(withJSONObject: session, options: .prettyPrinted))
            .write(to: app.workspace.appendingPathComponent("session.json"))

        let recs: [[String: Any]] = [
            [
                "seq": 1,
                "at_ms": 1_790_000_000_001 as Int64,
                "message": ["User": ["text": "LEGACY_OLD_USER_MSG"]],
            ],
            [
                "seq": 2,
                "at_ms": 1_790_000_000_002 as Int64,
                "message": [
                    "Staff": [
                        "round": 1,
                        "trigger": "User",
                        "parts": [
                            ["Text": "LEGACY_OLD_STAFF_REPLY"],
                            [
                                "Step": [
                                    "id": "step-1",
                                    "title": ["Tool": "Read"],
                                    "status": "Completed",
                                    "elapsed_ms": 12,
                                ]
                            ],
                        ],
                        "status": "Done",
                        "elapsed_ms": 50,
                    ]
                ],
            ],
            [
                "seq": 3,
                "at_ms": 1_790_000_000_003 as Int64,
                "message": [
                    "WorkerFinished": [
                        "node_id": 0,
                        "dispatch_id": "d-legacy-1",
                        "outcome": "Succeeded",
                        "text": english ? "Legacy Worker finished report" : "旧 Worker 回报记录",
                    ]
                ],
            ],
        ]
        let jsonl = try recs.map { rec -> String in
            let data = try JSONSerialization.data(withJSONObject: rec)
            return String(decoding: data, as: UTF8.self)
        }.joined(separator: "\n") + "\n"
        try Data(jsonl.utf8).write(to: app.workspace.appendingPathComponent("messages-0000.jsonl"))

        let wishes: [[String: Any]] = [
            [
                "id": "w-keep-e2e",
                "title": "Keep Wish",
                "owner": "agent",
                "created_by": "staff",
                "area_id": app.area.id,
                "project_name_snapshot": app.area.displayName,
                "status": "open",
                "map_id": "map-keep-e2e",
                "created_at_ms": 1_790_000_000_000 as Int64,
                "updated_at_ms": 1_790_000_000_000 as Int64,
            ]
        ]
        try Data(JSONSerialization.data(withJSONObject: wishes, options: .prettyPrinted))
            .write(to: app.workspace.appendingPathComponent("wishes.json"))

        let mapObj: [String: Any] = [
            "id": "map-keep-e2e",
            "wish_id": "w-keep-e2e",
            "area_id": app.area.id,
            "destination_id": "dest",
            "destination_summary": "Keep Map Destination",
            "notes": "",
            "revision": 1,
            "nodes": [
                [
                    "id": "dest",
                    "title": "Keep Map Node",
                    "question_or_goal": "Verify map stays intact",
                    "category": "destination",
                    "actor": "hitl",
                    "status": "ready",
                    "blocked_by": [],
                    "updated_by": "staff",
                ]
            ],
            "decisions_so_far": [],
            "execution_approved": false,
            "updated_at_ms": 1_790_000_000_000 as Int64,
        ]
        try Data(JSONSerialization.data(withJSONObject: mapObj, options: .prettyPrinted))
            .write(to: app.workspace.appendingPathComponent("maps/map-keep-e2e.json"))
    }

    private static func readRecordedPrompts(_ url: URL) throws -> [String] {
        let content = try String(contentsOf: url, encoding: .utf8)
        return try content.split(separator: "\n").compactMap { line in
            guard let obj = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any] else {
                return nil
            }
            return obj["prompt"] as? String
        }
    }
}
