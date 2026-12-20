import E2EKit
import Foundation

public enum StaffWishHistoryFixture {
    /// 在独立项目的旧版备份里放入 16 条会话，使 480pt 的浮层需要滚动。
    /// 第一条包含长标题、跨行消息和第五条哨兵，末条用于确认滚动到底。
    public static func install(brain: URL, area: AreaRow) throws -> (URL, Data) {
        let key = StaffKnowledgeMapShowcaseData.sha256Hex("desktop:\(area.workspaceId):\(area.id)")
        let directory = brain.appendingPathComponent("projects/\(key)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let file = directory.appendingPathComponent("tasks.v2.bak.json")
        let messages = [
            ["role": "user", "text": "请核对跨项目归档，保留每条记录原有的项目和会话顺序。"],
            ["role": "staff", "text": "核对结果\n" + String(repeating: "Long mixed-language preview 跨行浏览，确认右侧边界完整。", count: 3)],
            ["role": "user", "text": "还有遗漏吗？"],
            ["role": "staff", "text": "第四条预览结束。"],
            ["role": "user", "text": "第五条不应显示"],
        ]
        let tasks: [[String: Any]] = (1...16).map { index in
            ["id": "legacy-\(index)", "updated_at": 17 - index, "messages": messages,
             "title": index == 1 ? "归档核对 · 跨项目工作空间里的一条很长的历史会话标题，展开后仍能读完整段标题" : "历史记录 \(index)"]
        }
        let data = try JSONSerialization.data(withJSONObject: ["tasks": tasks])
        try data.write(to: file, options: .withoutOverwriting)
        return (file, data)
    }
}
