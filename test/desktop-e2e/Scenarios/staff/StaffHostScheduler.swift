import E2EKit
import Fixtures
import Foundation

/// 模拟 ACP 只返回证据，不操作节点。读取真实宿主持久化的图和请求记录。
@MainActor
enum StaffHostScheduler {
    nonisolated static let name = "staff-host-scheduler"
    nonisolated static let stoppedName = "staff-worker-stopped-en"

    static func verifyStop(_ session: Session, root: URL, approve: String) async throws {
        try await session.step("旧图运行时跳过人工问题，节点不得假报待验收") {
            try await session.visualClick("点击中栏 \(approve)")
            try await Task.sleep(nanoseconds: 2_000_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "question", text: "中栏显示人工问题、A 和 B 选项与 Skip 按钮，右栏等待回答，没有工具审批卡。")
            ]), "03-question.png")
            try await session.visualClick("点击人工问题卡 Skip 按钮")
            var declined = false
            for _ in 0..<60 {
                let run = StaffKnowledgeMapFixture.workspaceWorkerRunFiles(root).first.flatMap(StaffKnowledgeMapFixture.readJSON)
                declined = run?["last_error"] as? String == "staff.map_worker.request_declined"
                if declined { break }
                try await Task.sleep(nanoseconds: 200_000_000)
            }
            guard declined, let map = StaffKnowledgeMapFixture.workspaceMapFiles(root).first.flatMap(StaffKnowledgeMapFixture.readJSON),
                  let nodes = map["nodes"] as? [[String: Any]], nodes.first?["status"] as? String == "running",
                  StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_permission.jsonl")).first?["allowed"] as? Bool == true,
                  StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent("worker_question.jsonl")).first?["action"] as? String == "decline"
            else { throw E2EError.product("旧图跳过问题夹具未保留原始运行节点") }
            try await Task.sleep(nanoseconds: 500_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "stopped", text: "跳过后右栏出现失败原因，调研节点显示 Check needed，人工问题已撤下，聊天没有误报三项已完成。")
            ]), "04-stopped.png")
            try await session.visualClick("点击右栏首个 Audit codebase 节点查看详情")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "detail", text: "旧图调研节点详情中长目标有折行，未出现已交卷、确认完成或原始错误键。")
            ]), "05-detail.png")
            return "跳过后只修正展示，保留旧图状态"
        }
    }

    static func verify(_ session: Session, root: URL, approve: String) async throws {
        func records(_ name: String) -> [[String: Any]] {
            StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent(name + ".jsonl"))
        }
        func control() -> String? {
            guard let file = StaffKnowledgeMapFixture.workspaceMapFiles(root).first,
                  let map = StaffKnowledgeMapFixture.readJSON(file),
                  let state = map["host_schedule"] as? [String: Any] else { return nil }
            return state["control"] as? String
        }
        func waitFor(_ label: String, _ condition: () -> Bool) async throws {
            for _ in 0..<180 {
                if condition() { try await Task.sleep(nanoseconds: 400_000_000); return }
                try await Task.sleep(nanoseconds: 250_000_000)
            }
            throw E2EError.product("等待\(label)超时，状态 \(control() ?? "unknown")")
        }
        try await session.step("一次批准后连续调度，冻结复核期间不得派发后继") {
            guard records("turns").isEmpty, control() == "unapproved" else {
                throw E2EError.product("未授权已派发")
            }
            try await session.visualClick("点击中间「\(approve)」")
            try await waitFor("首轮") { records("turns").count == 1 }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "activity", text: "状态条有最近活动与时间，调研执行中，后继未开始，没有原始命令或回包。")
            ]), "03-activity.png")
            try await session.visualClick("点击右栏放大全图")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "expanded", text: "全图展开后仍只有第一项执行中，其他节点与连线可辨，无裁切。")
            ]), "04-expanded.png")
            try await session.visualClick("点击关闭放大的推进图，回到三栏")
            try Data().write(to: root.appendingPathComponent("allow-work"))
            try await waitFor("只读复核") { records("reviews").count == 1 }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "pending", text: "当前节点在等待复核，第二项尚未开始，未把复核显示成继续执行。")
            ]), "05-review.png")
            guard records("turns").count == 2 else { throw E2EError.product("复核前越过首节点") }
            try Data().write(to: root.appendingPathComponent("allow-review"))
            try await waitFor("最终验收") { control() == "awaiting_acceptance" }
            let turns = records("turns")
            guard turns.compactMap({$0["node_id"] as? String}) == ["n_research", "n_research", "n_proto", "n_exec"],
                  Set(turns.compactMap({$0["turn_id"] as? String})).count == 4,
                  Set(turns.compactMap({$0["attempt_id"] as? String})).count == 3,
                  Set(turns.compactMap({$0["pid"] as? Int})).count == 1,
                  records("worker_sessions").count == 1,
                  records("reviews").count == 3 else { throw E2EError.product("调度或复核次数异常") }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "accept", text: "三项完成，中栏只出现一次最终验收入口，按钮清晰。")
            ]), "06-accept.png")
            try await session.visualClick("点击确认验收完成")
            try await waitFor("验收落盘") { control() == "accepted" }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "accepted", text: "四项均已完成，验收卡收起，没有重复执行。")
            ]), "07-accepted.png")
            return "同一主会话，三项派发、四轮回包、三次独立复核、一次验收"
        }
    }
}
