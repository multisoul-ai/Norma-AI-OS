import Foundation

/// Simulated data only. Keep the same bytes across relaunches and language changes.
public enum StaffOpenUIFixture {
    public static func install(root: URL, workspace: String, empty: Bool) throws -> URL {
        let ws = root.appendingPathComponent("workspaces/\(StaffKnowledgeMapShowcaseData.sha256Hex(workspace).prefix(16))")
        try FileManager.default.createDirectory(at: ws, withIntermediateDirectories: true)
        let metadata: [String: Any] = [
            "session_id": "openui-fixture", "desktop_workspace_id": workspace,
            "memory_summary": "", "summary_watermark_seq": 0, "prompt_cursor_seq": 1,
            "last_message_seq": 1, "segment_index": 0, "round": 1, "active_proposals": [],
            "active_workers": [], "active_questions": [], "policy_overrides": [], "updated_at_ms": 1_780_000_000_000,
        ]
        try JSONSerialization.data(withJSONObject: metadata).write(to: ws.appendingPathComponent("session.json"))

        typealias Row = (String, String, String)
        func block(_ kind: String, _ title: String, _ rows: [Row]) throws -> String {
            let data: [String: Any] = [
                "kind": kind, "title": title,
                "rows": empty ? [] : rows.map { ["status": $0.0, "label": $0.1, "detail": $0.2] },
            ]
            let json = try JSONSerialization.data(withJSONObject: data, options: [.sortedKeys])
            return "```openui\n\(String(decoding: json, as: UTF8.self))\n```"
        }
        let smoke = try block("report", "桌面端 E2E 冒烟检查", [
            ("passed", "恢复会话", "离线重启后，最近的对话和本地草稿都已恢复。"),
            ("failed", "导出项目快照", "导出目录只读，保存失败。原始文件保持不变，需改用有写入权限的本地目录后重试。"),
            ("uncovered", "多显示器切换", "当前仅连接一台显示器，尚无跨屏拖动的验证结果。"),
            ("passed", "只读回放", "历史消息中的操作没有再次执行。"),
            ("passed", "键盘焦点", "关闭面板后可在原对话中继续输入。"),
            ("uncovered", "断网重连", "待模拟离线到在线的状态变化。"),
        ])
        let options = try block("comparison", "离线阅读方案", [
            ("preferred", "独立阅读窗", "保留对话位置，同时查看完整明细。需要处理焦点切换和窗口回收，预计两天。"),
            ("alternative", "侧栏预览", "不增加窗口，预计一天。窄屏下需要收起侧栏，无法同时浏览两份材料。"),
            ("deferred", "内嵌交互表单", "需要额外权限审计，估计一周。审批仍由原生界面处理。"),
        ])
        let progress = try block("progress", "工作空间迁移", [
            ("done", "建立离线备份", "已保存当前项目的本地快照。"),
            ("done", "检查目录结构", "路径和文件数与清单一致。"),
            ("active", "导入历史对话", "分批校验长消息和附件引用，保留原始时间戳及会话顺序，遇到缺失的附件时写入核对清单。完成后会按项目逐一比对最近十条消息，确保历史记录可读。"),
            ("pending", "抽样验收", "待核对三个工作空间的最近记录。"),
        ])
        let text = [empty ? "```openui\n{\"kind\":\"action\",\"action\":\"run\"}\n```" : "**离线演示** · 仅供查看",
                    smoke, options, progress].joined(separator: "\n\n")
        let reply: [String: Any] = ["round": 1, "trigger": "User", "status": "Done", "elapsed_ms": 900, "parts": [["Text": text]]]
        let record: [String: Any] = ["seq": 1, "at_ms": 1_780_000_000_000, "message": ["Staff": reply]]
        let file = ws.appendingPathComponent("messages-0000.jsonl")
        var bytes = try JSONSerialization.data(withJSONObject: record, options: [.sortedKeys])
        bytes.append(10)
        try bytes.write(to: file)
        return file
    }
}
