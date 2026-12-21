import E2EKit
import Fixtures
import Foundation

/// 每个回合只完成一个节点。驱动不执行中间确认，依靠真实 ACP 回执与地图文件核实三次推进和唯一验收。
@MainActor
public enum StaffWorkerAutonomy {
    public nonisolated static let name = "staff-worker-autonomy"
    public nonisolated static let englishName = "staff-worker-autonomy-en"

    static func verify(_ session: Session, root: URL, approve: String, english: Bool) async throws {
        let accept = english ? "Accept & finish" : "确认验收完成"
        try await session.step("一次派发后三轮自主推进，只在最终交付时请求用户验收") {
            try await session.visualClick("点击中栏的「\(approve)」按钮")
            let deadline = Date().addingTimeInterval(45)
            func records(_ file: String) -> [[String: Any]] {
                StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent(file + ".jsonl"))
            }
            func destination() -> String? {
                let map = StaffKnowledgeMapFixture.workspaceMapFiles(root).first.flatMap(StaffKnowledgeMapFixture.readJSON)
                return (map?["nodes"] as? [[String: Any]])?.first { $0["id"] as? String == "dest" }?["status"] as? String
            }
            while Date() < deadline {
                if destination() == "ready" && !records("super_wakeup").isEmpty { break }
                try await Task.sleep(nanoseconds: 200_000_000)
            }
            try await Task.sleep(nanoseconds: 750_000_000)
            let events = records("autonomy")
            guard destination() == "ready",
                  events.compactMap({ $0["turn"] as? Int }) == [1, 2, 3],
                  events.compactMap({ $0["test_exit"] as? Int }) == [1, 0],
                  events.first?["search"] as? Bool == true,
                  events.contains(where: { $0["question"] as? String == "decline" }),
                  records("worker_sessions").count == 1, records("super_wakeup").count == 1 else {
                throw E2EError.product("预期三轮、一会话、一次交卷，实际 \(events)")
            }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "review", text: "中栏只有一张终点验收卡和「\(accept)」按钮，没有工具审批或技术提问。右侧三个 AI 节点均已完成，等待验收。")
            ]), "03-worker-review.png")
            try await session.visualClick("点击「\(accept)」")
            let finish = Date().addingTimeInterval(12)
            while destination() != "done" && Date() < finish { try await Task.sleep(nanoseconds: 200_000_000) }
            let run = StaffKnowledgeMapFixture.workspaceWorkerRunFiles(root).first.flatMap(StaffKnowledgeMapFixture.readJSON)
            guard destination() == "done", run?["status"] as? String == "completed",
                  run?["pause_reason"] == nil, records("super_wakeup").count == 1 else {
                throw E2EError.product("用户验收未落盘或重复交卷")
            }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "done", text: "验收卡已消失，当前任务完成，无重复审批或错误。")
            ]), "04-worker-done.png")
            return "同一 Worker 连续三轮，仅终点由用户确认"
        }
    }
}
