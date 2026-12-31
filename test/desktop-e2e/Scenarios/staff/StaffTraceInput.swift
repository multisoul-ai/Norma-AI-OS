import E2EKit
import Fixtures
import Foundation

/// 预置三项目、长表格回复和 120 条执行记录，连续逐字输入后检查最新记录与草稿。
@MainActor
public enum StaffTraceInput {
    public nonisolated static let name = "staff-trace-input"
    public static func run(_ session: Session) async throws {
        let root = try StaffKnowledgeMapFixture.install()
        var projectDirs: [URL] = []
        let keys = ["ZDOTDIR", "NORMA_BRAIN_DIR", "CLAUDE_CONFIG_DIR"]
        let previous = Dictionary(uniqueKeysWithValues: keys.map { ($0, ProcessInfo.processInfo.environment[$0]) })
        defer {
            session.stop()
            for key in keys {
                if let value = previous[key] ?? nil { setenv(key, value, 1) } else { unsetenv(key) }
            }
            for path in [root] + projectDirs {
                try? FileManager.default.removeItem(at: path)
            }
        }
        setenv("ZDOTDIR", root.path, 1)
        setenv("NORMA_BRAIN_DIR", root.path, 1)
        setenv("CLAUDE_CONFIG_DIR", root.appendingPathComponent("claude-config").path, 1)

        try session.launch(language: "zh-Hans")
        _ = try await session.capturePixels()
        let database = try session.databaseURL()
        session.stop()

        try Catalog.seedWorkspace(database: database, name: "Norma 全场景工作空间")
        try Catalog.suppressFeatureGuide(database: database)
        projectDirs = try StaffKnowledgeMapShowcaseData.installProjects(
            database: database,
            workspaceName: "Norma 全场景工作空间"
        )
        let catalog = try session.catalog()
        guard let ws = catalog.workspaces.first(where: { $0.name == "Norma 全场景工作空间" }) else {
            throw E2EError.env("未找到预置的 showcase 工作空间")
        }
        let wsAreas = catalog.areas.filter { $0.workspaceId == ws.id }
        try Catalog.seedSetting(database: database, key: "wallpaper.kind", value: "builtin")
        try Catalog.seedSetting(database: database, key: "wallpaper.value", value: "wallpapers/norma-silver-moonscape.png")
        try Catalog.seedSetting(database: database, key: "appearance.theme.v1", value: "graphite")
        try session.launch(language: "en")
        try await session.resize(width: 1440, height: 870)
        try await session.step("浅色月景壁纸下检查幕僚空态和窄窗浮层") {
            try await enterStaff(session)
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "empty", text: "三栏空态可见银色月景壁纸，英文提示与输入框清晰。")
            ]), "wallpaper-empty.png")
            try await session.resize(width: 720, height: 760)
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "folded", text: "左右栏已收起，聊天区透出月景，输入框完整。")
            ]), "wallpaper-folded.png")
            try await session.visualClick("点击聊天区项目栏最右端的面板切换图标打开右栏")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "drawer", text: "右侧抽屉完整显示，背景文字未穿透。")
            ]), "wallpaper-drawer.png")
            try await session.visualClick("点击右栏抽屉右上角关闭按钮")
            try await session.visualClick("点击窗口顶部栏右侧的侧栏切换按钮展开愿望清单")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "overlay", text: "愿望清单以不透明浮层打开，底下的聊天文字不会穿透。")
            ]), "wallpaper-overlay.png")
            return "浅色壁纸、空态与窄窗侧栏"
        }
        session.stop()

        try Catalog.seedSetting(database: database, key: "appearance.theme.v1", value: "ink-black")
        try Catalog.seedSetting(database: database, key: "wallpaper.value", value: "wallpapers/norma-violet-nebula.png")
        try StaffKnowledgeMapShowcaseData.seedWorkspaceState(
            brainRoot: root,
            workspaceID: ws.id,
            areas: wsAreas
        )

        try StaffTraceInputFixture.install(root: root, workspaceID: ws.id)
        try session.launch(language: "zh-Hans")
        try await session.resize(width: 1440, height: 870)
        try await session.step("进入带长表格的幕僚会话，展开右侧执行流") {
            try await enterStaff(session)
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "wallpaper", text: "三栏透出同一张紫色星云壁纸，表头「事件」「说明」与正文一样清晰，右侧事项总览列表清晰。")
            ]), "wallpaper-dark.png")
            try await session.visualClick("点击右侧某个子任务进入详情，展开任务操作中的执行流按钮")
            try await session.visualClick("点击中栏底部消息输入框")
            let draft = "abcdefghijklmnopqrstuvwx"
            let start = Date()
            for c in draft { try await session.type(String(c)) }
            let elapsed = Date().timeIntervalSince(start)
            print("TRACE_INPUT_SECONDS \(elapsed)")
            let frame = try await session.visualCheck([
                VisualCriterion(id: "input", text: "中栏输入框草稿为 abcdefghijklmnopqrstuvwx，次序正确且无丢字；上方的 Markdown 表格清晰可见。"),
                VisualCriterion(id: "latest", text: "右侧执行流展开，第一条为 Step 120，下面可见详情，未溢出到下方补充指令输入框。")
            ])
            try session.save(frame, "trace-input.png")
            // 一行工具记录有长于视口的详情。向下滚动近两屏，验证第二条还能进入视口。
            try await session.scroll(xFraction: 0.84, yFraction: 0.43, deltaY: -138)
            let scrolled = try await session.visualCheck([
                VisualCriterion(id: "history", text: "右侧执行流可见 Step 119，中栏草稿和表格仍保留。")
            ])
            try session.save(scrolled, "trace-scroll.png")
            return "逐字输入用时 \(elapsed) 秒（包含驱动每次等待 60ms）"
        }
    }

    private static func enterStaff(_ session: Session) async throws {
        try await session.visualClick("点击 Norma 全场景工作空间 卡片进入")
        try await session.visualClick("点击 Norma-AI-OS 项目卡片进入画布")
        try await session.visualClick("点击底栏最左侧的圆形头像进入幕僚模式")
    }
}
