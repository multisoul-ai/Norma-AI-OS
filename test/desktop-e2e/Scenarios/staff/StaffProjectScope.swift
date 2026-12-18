import E2EKit
import Fixtures
import Foundation

@MainActor
enum StaffProjectScope {
    nonisolated static let name = "staff-project-scope"
    nonisolated static let englishName = "staff-project-scope-en"
    static let beta = "Beta – Desktop Integration and Accessibility Research"

    static func check(_ session: Session, root: URL, english: Bool) async throws {
        let scope = english ? "All projects in this workspace" : "当前空间所有项目"
        let appearance = english ? "英文浅色，白底深色文字" : "中文深色，深底浅色文字"
        try await session.step("默认范围与真实名册") {
            try await session.resize(width: 1024, height: 800)
            try await session.visualClick("进入 Staff Workspace 卡片")
            try await session.visualClick("点击底栏左侧 Norma 圆形头像进入幕僚")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "default", text: "\(appearance)。主面板查看范围完整显示 \(scope)，执行项目只有 Alpha，左侧筛选独立，输入框可用。")
            ]), "01-default.png")
            try await query(session, root: root, message: "SCOPE-ALL", expected: ["Alpha", beta], owner: "Alpha", count: 1)
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "all", text: "任务标题上方有 \(scope) 和 Alpha 执行项目，回复列出 Alpha 和 Beta，没有 Outside。")
            ]), "02-all.png")
            return "真实 CLI 只返回本空间两个项目，只有 Alpha 可执行"
        }
        try await session.step("展开查看范围并手选长项目名") {
            try await session.click(local: CGPoint(x: 152, y: 92), on: try await session.capturePixels())
            try await session.resize(width: 900, height: 800)
            try await session.click(local: CGPoint(x: 464, y: 99), on: try await session.capturePixels())
            let menu = try await session.visualLocate("确认菜单勾选 \(scope)，只有 Alpha、Beta 两个项目，长名称可辨，无 Outside。定位 Beta 行。")
            try session.save(menu.frame, "03-menu.png")
            try await session.click(local: menu.point, on: menu.frame)
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "single", text: "菜单收起，查看范围为 Beta，左栏仍筛选所有项目，长项目名不挤压箭头或溢出。")
            ]), "04-single.png")
            let text = "SCOPE-SINGLE " + String(repeating: "Read the available project roster and report the project name. ", count: 3)
            try await query(session, root: root, message: text, expected: [beta], owner: beta, count: 2)
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "beta", text: "中央标题上方为 Beta，长消息正常折行，回复只列出 Beta，没有 Alpha 或 Outside。两条任务分属各自项目。")
            ]), "05-wrapped.png")
            return "手选只可查看 Beta，无额外任务和 Worker"
        }
        try await session.step("恢复默认并切到空空间") {
            try await session.click(local: CGPoint(x: 152, y: 92), on: try await session.capturePixels())
            let reset = try await session.visualLocate("确认查看范围恢复为 \(scope)，定位顶栏 Staff Workspace 选择器")
            try session.save(reset.frame, "06-reset.png")
            try await session.click(local: reset.point, on: reset.frame)
            try await session.visualClick("选择 Empty Space")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "empty", text: "Empty Space 显示没有项目提示，旧任务、执行项目和发送框均已消失。")
            ]), "07-empty.png")
            return "新建不继承手选范围，空空间没有原项目残留"
        }
    }

    private static func query(_ session: Session, root: URL, message: String, expected: Set<String>, owner: String, count: Int) async throws {
        try await session.click(local: CGPoint(x: 494, y: 692), on: try await session.capturePixels())
        try await session.type(message)
        try await session.shortcut(key: 36, modifiers: [])
        for _ in 0..<100 {
            let records = try StaffFixture.records(root, "scope.jsonl")
            let tasks = try StaffFixture.tasks(root)
            if records.count == count, let record = records.last,
               let projects = record["projects"] as? [[String: Any]],
               let task = tasks.first(where: { $0["id"] as? String == record["task"] as? String }),
               let messages = task["messages"] as? [[String: Any]],
               messages.contains(where: { StaffFixture.replyText($0)?.contains("Visible projects") == true }) {
                guard projects.count == expected.count, Set(projects.compactMap { $0["name"] as? String }) == expected,
                      projects.filter({ $0["execution"] as? Bool == true }).compactMap({ $0["name"] as? String }) == [owner],
                      tasks.count == count, tasks.allSatisfy({ ($0["workers"] as? [Any])?.isEmpty == true }),
                      Set(tasks.compactMap { $0["project_id"] as? String }).count == count else {
                    throw E2EError.product("查看范围或执行项目不匹配 \(projects)")
                }
                return
            }
            try await Task.sleep(nanoseconds: 200_000_000)
        }
        throw E2EError.product("未收到真实名册回执或落盘回复")
    }
}
