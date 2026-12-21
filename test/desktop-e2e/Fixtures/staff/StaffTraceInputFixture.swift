import Foundation

public enum StaffTraceInputFixture {
    /// 最近 120 条与恢复会话的读取上限一致，条目同时含短标题和多行工具详情。
    public static func install(root: URL, workspaceID: String) throws {
        let hash = StaffKnowledgeMapShowcaseData.sha256Hex(workspaceID).prefix(16)
        let ws = root.appendingPathComponent("workspaces/\(hash)")
        var trace = Data()
        for i in 1...120 {
            let entry: [String: Any] = [
                "seq": i, "at_ms": 1_780_000_000_000 + i, "kind": "tool",
                "title": "Step \(i)", "detail": String(repeating: "Read file · 核对工作空间，输出详情。", count: 16)
            ]
            trace.append(try JSONSerialization.data(withJSONObject: entry))
            trace.append(10)
        }
        try trace.write(to: ws.appendingPathComponent("maps/map-sync.trace.jsonl"))
        let file = ws.appendingPathComponent("messages-0000.jsonl")
        var rows = try String(contentsOf: file, encoding: .utf8).split(separator: "\n").map(String.init)
        let header = "| 事件 | 说明 |\n|---|---|\n"
        let table = header + (1...12).map { "| 第 \($0) 项 | 统计工具耗时，保留原始采样数据 |" }.joined(separator: "\n")
        let reply: [String: Any] = ["round": 2, "trigger": "User", "status": "Done",
                                    "elapsed_ms": 1300, "parts": [["Text": table + "\n\n" + table]]]
        let message: [String: Any] = ["seq": 6, "at_ms": 1_780_000_001_000, "message": ["Staff": reply]]
        rows[5] = String(decoding: try JSONSerialization.data(withJSONObject: message), as: UTF8.self)
        try (rows.joined(separator: "\n") + "\n").write(to: file, atomically: true, encoding: .utf8)
    }
}
