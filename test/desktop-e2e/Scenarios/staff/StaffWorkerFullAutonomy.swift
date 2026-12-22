import E2EKit
import Fixtures
import Foundation

/// 仅点击原有的推进图派发按钮。两次权限 RPC 应自动放行，人工问题保留到暂停。
@MainActor
enum StaffWorkerFullAutonomy {
    nonisolated static let name = "staff-worker-full-autonomy"
    nonisolated static let englishName = "staff-worker-full-autonomy-en"

    static func verify(_ session: Session, root: URL, approve: String, english: Bool) async throws {
        let active = english ? "Full autonomy" : "完全自主"
        let pause = english ? "Pause" : "暂停"
        let tools = english ? ["Delete", "Read"] : ["Read", "Delete"]
        let pending = "staff.map_worker.permission_pending"
        let enabled = "staff.map_worker.full_enabled"
        let allowed = "staff.map_worker.full_allowed"
        let revoked = "staff.map_worker.full_revoked"

        func records(_ file: String) -> [[String: Any]] {
            StaffKnowledgeMapFixture.readJSONL(root.appendingPathComponent(file + ".jsonl"))
        }
        func run() -> [String: Any] {
            StaffKnowledgeMapFixture.workspaceWorkerRunFiles(root).first.flatMap(StaffKnowledgeMapFixture.readJSON) ?? [:]
        }
        func traces() -> [[String: Any]] {
            StaffKnowledgeMapFixture.workspaceWorkerTraceFiles(root).first.map(StaffKnowledgeMapFixture.readJSONL) ?? []
        }
        func titles() -> [String] {
            traces().compactMap { $0["title"] as? String }.filter { [pending, enabled, allowed, revoked].contains($0) }
        }
        func waitFor(_ label: String, _ ready: () -> Bool) async throws {
            let deadline = Date().addingTimeInterval(20)
            while Date() < deadline {
                if ready() { return }
                try await Task.sleep(nanoseconds: 150_000_000)
            }
            throw E2EError.product("等待\(label)超时，轨迹 \(titles())，回执 \(records("full_replies"))")
        }
        func checkReplies(paused: Bool) throws {
            let replies = records("full_replies")
            let ids = replies.compactMap { $0["id"] as? Int }
            // 811 是派发后的首个请求，812 在收到首份回执后才发出。暂停时表单 813 可能收到 decline 或断连。
            guard ids.count == replies.count, ids == [811, 812] || (paused && ids == [811, 812, 813]) else {
                throw E2EError.product("回执重复、缺失或提前处理了人工问题 \(replies)")
            }
            for (id, reply) in zip(ids, replies) {
                let result = reply["result"] as? [String: Any]
                if id == 813 {
                    guard result?["action"] as? String == "decline", result?["content"] == nil else {
                        throw E2EError.product("撤权时不得代答人工问题 \(reply)")
                    }
                } else {
                    let outcome = result?["outcome"] as? [String: String]
                    guard outcome == ["outcome": "selected", "optionId": "one-\(id)"] else {
                        throw E2EError.product("ACP 必须选中本请求的 allow_once，实际 \(reply)")
                    }
                }
            }
            let details = traces().filter { $0["title"] as? String == allowed }.compactMap { $0["detail"] as? String }
            guard details == tools, titles() == [enabled, allowed, allowed] + (paused ? [revoked] : []) else {
                throw E2EError.product("授权、两次放行和撤权须按序留痕，放行只记录工具名，实际 \(titles()) \(details)")
            }
        }

        guard let mapFile = StaffKnowledgeMapFixture.workspaceMapFiles(root).first,
              let mapID = StaffKnowledgeMapFixture.readJSON(mapFile)?["id"] as? String,
              records("worker_sessions").isEmpty else { throw E2EError.product("派发前应有一张待授权图且未启动 Worker") }
        let runID = try await session.step("派发即完全自主，首个请求与后续请求自动放行，保留人工问题") {
            try await session.visualClick("点击中栏「\(approve)」常规派发")
            try await waitFor("两次 ACP 回执和执行流") {
                records("full_replies").count >= 2 && titles().filter { $0 == allowed }.count >= 2
            }
            guard let id = run()["run_id"] as? String, !id.isEmpty, run()["map_id"] as? String == mapID,
                  StaffKnowledgeMapFixture.readJSON(mapFile)?["execution_approved"] as? Bool == true else {
                throw E2EError.product("Worker 未绑定到已派发的本图")
            }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "active", text: "无确认框、模式开关或审批卡。右栏显示「\(active)」状态和一个「\(pause)」按钮，执行流有两条自动批准记录，只展示工具名，语言正确。"),
                VisualCriterion(id: "question", text: "中栏只显示一份人工问题，长文字自然换行，选项 A、B 均未选中，无裁切或重叠。")
            ]), "03-full-active.png")
            try checkReplies(paused: false)
            return id
        }

        try await session.step("收起和重新展开执行流不影响完全自主") {
            try await session.visualClick("点击右栏 Worker 的收起流或 Hide Trace 按钮")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "collapsed", text: "执行流与补充输入框已收起。完全自主标记、暂停按钮和未回答的人工问题保留，无额外设置。")
            ]), "04-full-collapsed.png")
            try await session.visualClick("点击右栏 Worker 的执行流或 Live Trace 按钮，重新展开执行流")
            try checkReplies(paused: false)
            return "收起与重开期间没有重复审批或代答"
        }

        try await session.step("直接暂停，确认没有恢复执行") {
            try await session.visualClick("点击右栏「\(pause)」")
            try await waitFor("手动暂停落盘和撤权记录") {
                run()["pause_reason"] as? String == "staff.map_worker.pause_user" && titles().contains(revoked)
            }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "paused", text: "右栏显示手动暂停，执行流可见撤权记录，完全自主标记消失，显示继续推进按钮。审批卡和人工问题均已撤下，没有交卷、报错或恢复执行。")
            ]), "05-full-paused.png")
            try checkReplies(paused: true)
            let final = run()
            guard final["run_id"] as? String == runID, final["map_id"] as? String == mapID,
                  final["status"] as? String == "paused_hitl", final["pause_reason"] as? String == "staff.map_worker.pause_user",
                  final["queued_messages"] as? Int == 0, final["last_error"] == nil,
                  records("worker_sessions").count == 1, records("super_wakeup").isEmpty,
                  records("prompts").filter({ $0["role"] as? String == "map_worker" }).count == 1 else {
                throw E2EError.product("撤权后必须保持原运行暂停，不得续跑或交卷 \(final)")
            }
            return "同一运行已手动暂停，无续跑、代答或重复授权"
        }
    }
}
