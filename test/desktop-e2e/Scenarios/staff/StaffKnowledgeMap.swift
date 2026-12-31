import E2EKit
import Fixtures
import Foundation
import CryptoKit

/// 验收幕僚 V2 完整闭环：单会话 + 愿望清单 + Search/map create/wrapped patch + 建图推进决策卡（含智能体选择）
/// + 自动派发无找不到工作区错误 + 单 Worker 复用连续自动推进 + 人工决策卡拍板 + 迷雾展开 + 放大横图/决策/雷达/窄窗。
@MainActor
public enum StaffKnowledgeMap {
    public nonisolated static let name = "staff-knowledge-map"
    public nonisolated static let englishName = "staff-knowledge-map-en"

    enum Flow { case standard, autonomous, hosted, stopped, fullAutonomy }

    static func run(_ session: Session, english: Bool = false, flow: Flow = .standard) async throws {
        let hosted = flow == .hosted
        let autonomy = flow != .standard
        let root = try StaffKnowledgeMapFixture.install(in: hosted ? session.dataRoot : nil)
        if autonomy { try Data().write(to: root.appendingPathComponent("autonomy-test")) }
        if flow == .stopped { try Data().write(to: root.appendingPathComponent("stop-test")) }
        var project: URL?
        let keys = ["ZDOTDIR", "NORMA_BRAIN_DIR", "CLAUDE_CONFIG_DIR", "NORMA_HOST_SCHEDULER_V1", "NORMA_HOST_CHECKS_V1","NORMA_HOST_FIXTURE_SHA256"]
        let previous = Dictionary(uniqueKeysWithValues: keys.map { ($0, ProcessInfo.processInfo.environment[$0]) })
        defer {
            session.stop()
            if let output = session.output {
                try? FileManager.default.copyItem(at: root, to: output.appendingPathComponent("staff-kmap-evidence"))
            }
            for key in keys {
                if let value = previous[key] ?? nil { setenv(key, value, 1) } else { unsetenv(key) }
            }
            for path in [root, project].compactMap({ $0 }) {
                try? FileManager.default.removeItem(at: path)
            }
        }
        let isolatedHome = flow == .fullAutonomy ? root.appendingPathComponent("home") : nil
        if let isolatedHome {
            try FileManager.default.createDirectory(at: isolatedHome, withIntermediateDirectories: true)
            try Data().write(to: root.appendingPathComponent("full-autonomy-test"))
            unsetenv("NORMA_HOST_SCHEDULER_V1")
        }
        if hosted {
            let adapter = try Data(contentsOf: root.appendingPathComponent("adapters/node_modules/.bin/claude-agent-acp"))
            let digest = SHA256.hash(data: adapter).map { String(format: "%02x", $0) }.joined()
            setenv("NORMA_HOST_FIXTURE_SHA256", digest, 1)
            setenv("NORMA_HOST_SCHEDULER_V1", "1", 1)
            let checks = (1...3).map { ["artifact": "step\($0).txt", "command": "check \($0)", "success": "ok-\($0)"] }
            setenv("NORMA_HOST_CHECKS_V1", String(decoding: try JSONEncoder().encode(checks), as: UTF8.self), 1)
        }
        setenv("ZDOTDIR", root.path, 1)
        setenv("NORMA_BRAIN_DIR", root.path, 1)
        setenv("CLAUDE_CONFIG_DIR", root.appendingPathComponent("claude-config").path, 1)
        let language = english ? "en" : "zh-Hans"
        try session.launch(language: language, homeDirectory: isolatedHome)
        _ = try await session.capturePixels()
        let database = try session.databaseURL()
        guard let dataRoot = session.dataRoot else { throw E2EError.env("缺少隔离数据根目录") }
        session.stop()
        try Catalog.seedWorkspace(database: database, name: "Knowledge Map WS")
        try Catalog.suppressFeatureGuide(database: database)
        if let isolatedHome {
            try CanvasPresentationFixture.authorize(database: database, homeDirectory: isolatedHome)
        } else {
            try StaffAutoDispatch.copyEngineAuthorizations(into: database)
        }
        try VoiceConfigurationFixture.theme(database: database, id: english ? "sapphire-night" : "ink-black")
        project = try CanvasProjectFixture.install(dataRoot: dataRoot, workspaceName: "Knowledge Map WS")
        try session.launch(language: language, homeDirectory: isolatedHome)
        try await session.resize(width: 1360, height: 840)

        let newTaskPlaceholder = english ? "New task" : "新建任务"
        let noProjectBtn = english ? "No project access" : "未授权项目目录"
        let taskActionsBtn = english ? "Task actions" : "任务操作"
        let overviewBackBtn = english ? "Overview" : "总览"
        let catalogBtn = english ? "Features" : "功能卡片"
        let execNodeTitle = english ? "Implement core" : "实现核心代码"
        let allowPermBtn = english ? "Allow" : "允许继续"
        let approveBtn = english ? "Approve & auto-drive" : "同意并持续推进"
        let hitlBtn = english ? "Approve & continue" : "确认通过并继续推进"
        let decisionsTab = english ? "Decisions" : "决策记录"

        try await session.step("进入工作空间常驻幕僚单会话，检查顶部脉冲条与三栏骨架") {
            session.videoCaption("进入隔离测试项目，打开幕僚会话")
            try await session.visualClick("点击 Knowledge Map WS 工作空间卡片进入")
            try await session.visualClick("点击 E2E Project 项目进入画布")
            try await session.visualClick("点击底栏最左侧的浅紫发圆形头像进入幕僚模式")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "three-pane", text: "整体为三栏布局：左侧为「\(newTaskPlaceholder)」输入框、搜索栏与功能卡片菜单，中间顶部内嵌项目脉冲条（含 E2E Project）且下方为单一长会话对话区（空态带 Norma 圆形头像与「\(newTaskPlaceholder)」标题），右侧为总览空态面板（无推进图 DAG 画布、无进度环）。无文字重叠或裁切。")
            ]), "01-three-pane-empty.png")
            return "工作空间单会话三栏骨架正常"
        }

        try await session.step("新建愿望并一键拆解，验证 Search/map create/wrapped patch、建图决策卡与人机节点区分") {
            session.videoCaption("创建愿望，查看 AI 步骤和人工关卡")
            try await session.visualClick("点击左侧顶部的「\(newTaskPlaceholder)」输入框")
            let taskTitle = english ? "Ship Progress Map V2" : "完成推进图 V2 重构"
            try await session.type(taskTitle)
            try await session.visualClick("点击左侧新建任务输入区下方的「\(noProjectBtn)」项目选择器")
            try await session.visualClick("在弹出的项目下拉菜单中点击 E2E Project")
            try await session.visualClick("点击左侧输入框中已输入的「\(taskTitle)」文本重新聚焦")
            try await session.shortcut(key: 36, modifiers: [])
            // PR #334 起，创建 Agent 愿望会自动触发 chart_map 回合；直接等待建计划完成，避免重复点击误触切换后的编辑按钮。
            let deadline = Date().addingTimeInterval(35)
            var created = false
            while Date() < deadline {
                if let url = StaffKnowledgeMapFixture.workspaceMapFiles(root).first,
                   let obj = StaffKnowledgeMapFixture.readJSON(url),
                   let rev = obj["revision"] as? Int,
                   hosted ? (rev == 1 && (obj["host_schedule"] as? [String: Any])?["control"] as? String == "unapproved") : rev >= 2 {
                    created = true
                    break
                }
                try await Task.sleep(nanoseconds: 250_000_000)
            }
            guard created else {
                let res = StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("results.jsonl"))
                throw E2EError.product("新建任务自动拆解后未在 35s 内生成知识地图并完成 wrapped patch（rev>=2）；results=\(res)")
            }
            let searchLogs = StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("search_perm.jsonl"))
            guard searchLogs.contains(where: { ($0["allowed"] as? Bool) == true }) else {
                throw E2EError.product("项目根目录 Search 权限未一次放行：\(searchLogs)")
            }
            try await Task.sleep(nanoseconds: 600_000_000)
            if !autonomy {
                try session.save(try await session.visualCheck([
                    VisualCriterion(id: "ready-before-approval", text: "建计划后右栏以子任务列表展示各个步骤（含 AI 步骤与人工关卡），不再渲染推进图 DAG 画布、没有「推进图」入口按钮也没有「放大全图」图标。")
                ]), "02a-map-ready.png")
            }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "goal-approval-card", text: "中间单会话聊天流中可见计划更新胶囊，以及紧跟其下的暖色边框决策卡（包含「\(approveBtn)」主按钮、一期 ACP 引擎选择胶囊如 Claude Code/Codex/Antigravity 及模型下拉、AI 自动推进与人工决策项数摘要）。"),
                VisualCriterion(id: "human-vs-ai-map", text: autonomy ? "右侧总览列表显示三步 AI 任务，等待授权。中间决策卡可见授权项目路径。" : "右侧总览列表清晰展示待办子任务（包含调研、原型、决策与执行节点），顶部无「放大全图」图标、底部无「推进图」按钮。")
            ]), "02-map-created-approval-card.png")
            return "Search 一次放行、建计划+wrapped patch、建计划决策卡与无推进图入口全部通过"
        }

        switch flow {
        case .fullAutonomy:
            try await StaffWorkerFullAutonomy.verify(session, root: root, approve: approveBtn, english: english)
            return
        case .stopped:
            try await StaffHostScheduler.verifyStop(session, root: root, approve: approveBtn)
            return
        case .hosted:
            try await StaffHostScheduler.verify(session, root: root, approve: approveBtn)
            return
        case .autonomous:
            try await StaffWorkerAutonomy.verify(session, root: root, approve: approveBtn, english: english)
            return
        case .standard:
            break
        }
        try await session.step("一次授权后连续完成两步，同一 Worker 在人工关卡等待确认") {
            session.videoCaption("授权一次，观察同一 Worker 连续完成调研和原型")
            try await session.visualClick("点击中间聊天流决策卡上的「\(approveBtn)」蓝色主按钮")
            let deadline = Date().addingTimeInterval(45)
            var hitlReady = false
            while Date() < deadline {
                if let url = StaffKnowledgeMapFixture.workspaceMapFiles(root).first,
                   let obj = StaffKnowledgeMapFixture.readJSON(url),
                   let nodes = obj["nodes"] as? [[String: Any]] {
                    let rDone = nodes.first(where: { ($0["id"] as? String) == "n_research" })?["status"] as? String == "done"
                    let pDone = nodes.first(where: { ($0["id"] as? String) == "n_proto" })?["status"] as? String == "done"
                    let dReady = nodes.first(where: { ($0["id"] as? String) == "n_design" })?["status"] as? String == "ready"
                    if rDone && pDone && dReady {
                        hitlReady = true
                        break
                    }
                }
                try await Task.sleep(nanoseconds: 300_000_000)
            }
            let cliResults = StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("results.jsonl"))
            let received = StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("received.jsonl"))
            let workerSessions = StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_sessions.jsonl"))
            let guardChecks = StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_guard_check.jsonl"))
            guard hitlReady else {
                throw E2EError.product("同意推进后唯一 ACP Worker 未自动完成两步 AI 节点并推进到人工决策节点 n_design；results=\(cliResults), sessions=\(workerSessions)")
            }
            let steps = StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_steps.jsonl"))
            guard steps.compactMap({ $0["node"] as? String }) == ["n_research", "n_proto"],
                  steps.compactMap({ $0["turn"] as? Int }) == [1, 2],
                  StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_followup.jsonl")).isEmpty else {
                throw E2EError.product("每轮只完成一步，应自动续跑第二轮并停在人工关卡，实际为 \(steps)")
            }
            guard received.isEmpty else {
                throw E2EError.product("新架构严禁创建画布 PTY 卡片，但 received.jsonl 收到 \(received.count) 条 PTY 投递")
            }
            guard workerSessions.count == 1 else {
                throw E2EError.product("单张推进图应严格只启动 1 个 ACP Worker 会话，实际启动了 \(workerSessions.count) 个：\(workerSessions)")
            }
            guard guardChecks.contains(where: { ($0["code"] as? Int ?? 0) != 0 }) else {
                throw E2EError.product("BrainRole::MapWorker 越权调用 wish list 未被宿主拒绝：\(guardChecks)")
            }
            guard !StaffKnowledgeMapFixture.workspaceWorkerRunFiles(root).isEmpty,
                  !StaffKnowledgeMapFixture.workspaceWorkerTraceFiles(root).isEmpty else {
                throw E2EError.product("独立运行态 .worker.json 或轨迹 .trace.jsonl 未落盘")
            }
            // PR #334 起，ACP Worker 交卷改为持久化 TaskMessage::WorkerFinished（AttachWish）而非自动唤醒 Super。
            let wakeDeadline = Date().addingTimeInterval(20)
            var workerReported = false
            while Date() < wakeDeadline {
                let workspacesDir = root.appendingPathComponent("workspaces")
                if let wsDirs = try? FileManager.default.contentsOfDirectory(
                    at: workspacesDir,
                    includingPropertiesForKeys: nil
                ) {
                    for wsDir in wsDirs {
                        let files = (try? FileManager.default.contentsOfDirectory(
                            at: wsDir,
                            includingPropertiesForKeys: nil
                        )) ?? []
                        for file in files where file.lastPathComponent.hasPrefix("messages-") && file.pathExtension == "jsonl" {
                            let rows = StaffKnowledgeMapFixture.readJSONL(file)
                            if rows.contains(where: { row in
                                let msg = row["message"] as? [String: Any]
                                let finished = msg?["WorkerFinished"] as? [String: Any]
                                return finished?["outcome"] as? String == "Succeeded"
                            }) {
                                workerReported = true
                                break
                            }
                        }
                        if workerReported { break }
                    }
                }
                if workerReported { break }
                try await Task.sleep(nanoseconds: 250_000_000)
            }
            guard workerReported else {
                throw E2EError.product("D11 校验失败：ACP Worker 回合结束后未持久化 WorkerFinished 交卷回执")
            }
            try await Task.sleep(nanoseconds: 700_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "auto-progressed-hitl-card", text: "中间输入框上方出现暖色边框的人工决策关卡卡片（包含「\(hitlBtn)」按钮与「拍板接口方案」/「Approve protocol」标题），右侧总览列表中前两个 AI 任务已绿色完成、人工决策节点就绪待处理，且不存在推进图 DAG 画布或放大全图按钮。")
            ]), "03-auto-progressed-hitl-card.png")

            guard StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_followup.jsonl")).isEmpty,
                  StaffKnowledgeMapFixture.workspaceWorkerRunFiles(root).first.flatMap(StaffKnowledgeMapFixture.readJSON)?["status"] as? String == "paused_hitl" else {
                throw E2EError.product("用户拍板前必须停在人工关卡")
            }
            session.videoCaption("到达人工关卡，确认接口方案后继续")
            try await session.visualClick("点击输入框上方人工决策卡片中的「\(hitlBtn)」蓝色主按钮")
            let confirmDeadline = Date().addingTimeInterval(20)
            var designDoneAndResumed = false
            while Date() < confirmDeadline {
                let designDone = StaffKnowledgeMapFixture.workspaceMapFiles(root).first
                    .flatMap(StaffKnowledgeMapFixture.readJSON)
                    .flatMap { $0["nodes"] as? [[String: Any]] }?
                    .first(where: { ($0["id"] as? String) == "n_design" })?["status"] as? String == "done"
                let resumed = !StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_followup.jsonl")).isEmpty
                if designDone && resumed {
                    designDoneAndResumed = true
                    break
                }
                try await Task.sleep(nanoseconds: 250_000_000)
            }
            let sessionsAfterResume = StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_sessions.jsonl"))
            guard designDoneAndResumed && sessionsAfterResume.count == 1 else {
                throw E2EError.product("点击人工决策卡后 n_design 未完成或未复用同一保活 ACP 会话续跑：sessions=\(sessionsAfterResume.count)")
            }
            return "同意推进→零画布 PTY 卡→1 个 ACP Worker 连推 2 步 AI→越权隔离拒绝→独立 .worker.json/.trace.jsonl→WorkerFinished 回合交卷落盘→HITL 保活续跑全部通过"
        }

        try await session.step("目录外请求弹出审批卡，放行后跳过人工问题不再重试") {
            session.videoCaption("目录外读取等待审批，放行后只有人工问题等待回答")
            try await session.visualClick("点击右侧总览列表中的「\(execNodeTitle)」子任务进入子任务对话")
            try await session.visualClick("点击右侧子任务顶部的「\(taskActionsBtn)」按钮展开 Worker 状态条")
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "worker-permission",
                    text: english
                        ? "Center pane shows the Worker permission card for out-of-project Read (outside.txt) with Allow/Deny buttons; right pane Worker bar shows Needs Approval."
                        : "中栏出现目录外读取（outside.txt）的 Worker 审批请求卡（含「允许继续」/「拒绝」按钮），右侧 Worker 状态条显示「等待审批」。"
                )
            ]), "03a-worker-permission.png")
            try await session.visualClick("点击中栏 Worker 审批请求卡中的「\(allowPermBtn)」主按钮放行此次读取")
            try await session.visualClick("点击 Worker 人工问题卡中的跳过或 Skip 按钮")
            session.videoCaption("跳过后停止重试，显示原因并移除提问卡")
            let deadline = Date().addingTimeInterval(12)
            while Date() < deadline {
                let run = StaffKnowledgeMapFixture.workspaceWorkerRunFiles(root).first.flatMap(StaffKnowledgeMapFixture.readJSON)
                if run?["status"] as? String == "failed", run?["last_error"] as? String == "staff.map_worker.request_declined" {
                    let replies = StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_permission.jsonl"))
                    let prompts = StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_followup.jsonl"))
                    let answers = StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_question.jsonl"))
                    guard replies.count == 1, replies.first?["allowed"] as? Bool == true, prompts.count == 1,
                          answers.count == 1, answers.first?["action"] as? String == "decline" else {
                        throw E2EError.product("续跑没有自动审批或跳过后重复提问")
                    }
                    try session.save(try await session.visualCheck([
                        VisualCriterion(id: "worker-declined", text: "右侧 Worker 状态条下说明未收到授权或回答，语言与界面一致。中栏不再有提问卡片。")
                    ]), "03b-worker-declined.png")
                    return "工具自动批准，问题跳过后只回传一次，已显示具体原因"
                }
                try await Task.sleep(nanoseconds: 200_000_000)
            }
            throw E2EError.product("拒绝后未按权限受阻收口")
        }

        try await session.step("决策记录、全局雷达与窄窗抽屉回归（无推进图入口）") {
            session.videoCaption("核对总览、决策记录、全局雷达和窄窗抽屉")
            try await session.visualClick("点击右侧面板顶部的「\(overviewBackBtn)」返回按钮退出子任务对话")
            try await session.visualClick("点击右侧面板顶部的 \(decisionsTab) 标签")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "decisions-tab", text: "右侧切换为 \(decisionsTab) 视图，展示永久决策记录卡片（含建计划里程碑、同意推进、人工决策确认等记录），无重叠裁切。")
            ]), "05-decisions-tab.png")
            session.videoCaption("查看全局雷达，核对停止后的在跑数量")
            try await session.visualClick("点击左侧的「\(catalogBtn)」按钮打开下拉菜单")
            try await session.visualClick(
                english
                    ? "Features dropdown shows Overview/Decisions/Files/Radar with NO 'Progress Map' entry; click 'Radar'"
                    : "功能卡片下拉菜单仅含总览/决策记录/文件/全局雷达，不含「推进图」入口；点击其中的「全局雷达」"
            )
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "radar-tab", text: "右侧展示全局执行雷达（愿望进度环、目标进度、Worker 和内嵌决策），无推进图入口。")
            ]), "06-radar-tab.png")
            try await session.resize(width: 980, height: 760)
            session.videoCaption("窄窗口中核对右栏抽屉")
            try await session.visualClick("点击中栏顶部项目脉冲条最右侧的面板切换图标按钮，以窄窗浮层抽屉打开幕僚右栏")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "narrow-overlay", text: "980px 窄窗下幕僚右栏以浮层抽屉覆盖右侧，中间聊天区未变形。")
            ]), "07-narrow-overlay.png")
            return "决策记录、全局雷达与窄窗抽屉全部通过（无推进图入口）"
        }
    }
}
