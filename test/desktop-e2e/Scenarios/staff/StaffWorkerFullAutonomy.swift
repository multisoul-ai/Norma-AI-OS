import E2EKit
import Fixtures
import Foundation

/// 正常派发后先取消再授权。已等待与新到的权限各应只获一次放行，第三个 RPC 是全程保留的人工问题。
/// 同一运行撤权后留在手动暂停，不发起新的 Worker 回合，不向人工问题提交答案。
@MainActor
enum StaffWorkerFullAutonomy {
    nonisolated static let name = "staff-worker-full-autonomy"
    nonisolated static let englishName = "staff-worker-full-autonomy-en"

    static func verify(_ session: Session, root: URL, approve: String, english: Bool) async throws {
        let open = english ? "Full Autonomy…" : "完全自主…"
        let cancel = english ? "Cancel" : "取消"
        let confirm = english ? "Allow for This Run" : "仅本次授权"
        let active = english ? "Full Autonomy On" : "完全自主已开启"
        let revoke = english ? "Revoke & Pause" : "撤权并暂停"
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
        func checkWaiting() throws {
            guard records("full_replies").isEmpty, titles() == [pending] else {
                throw E2EError.product("确认风险前审批或提问已被处理，轨迹 \(titles())")
            }
        }
        func checkReplies(paused: Bool) throws {
            let replies = records("full_replies")
            let ids = replies.compactMap { $0["id"] as? Int }
            // 811 为预先挂起的请求，812 在收到首份回执后才发出。暂停时表单 813 可能收到 decline 或断连。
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
            guard details == tools, titles() == [pending, enabled, allowed, allowed] + (paused ? [revoked] : []) else {
                throw E2EError.product("授权、两次放行和撤权须按序留痕，放行只记录工具名，实际 \(titles()) \(details)")
            }
        }

        guard let mapFile = StaffKnowledgeMapFixture.workspaceMapFiles(root).first,
              let mapID = StaffKnowledgeMapFixture.readJSON(mapFile)?["id"] as? String,
              records("worker_sessions").isEmpty else { throw E2EError.product("派发前应有一张待授权图且未启动 Worker") }
        let runID = try await session.step("常规派发后，审批和人工问题均等待处理") {
            try await session.visualClick("点击中栏「\(approve)」常规派发")
            try await waitFor("本图 Worker 提交权限请求") { titles().contains(pending) }
            guard let id = run()["run_id"] as? String, !id.isEmpty, run()["map_id"] as? String == mapID,
                  StaffKnowledgeMapFixture.readJSON(mapFile)?["execution_approved"] as? Bool == true else {
                throw E2EError.product("Worker 未绑定到已派发的本图")
            }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "pending", text: "中栏显示 \(tools[0]) 审批卡和有 A、B 选项的人工问题。右栏本图 Worker 等待审批，有「\(open)」入口，尚未开启。")
            ]), "03-approval-pending.png")
            try checkWaiting()
            return id
        }

        try await session.step("核对本图有效期和高危风险，取消后保留待处理请求") {
            try await session.visualClick("点击右栏 Worker 的「\(open)」")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "scope", text: "确认框说明仅本图本次，包含待审批及后续权限，人工决策与终点验收仍由人处理，撤权会暂停。"),
                VisualCriterion(id: "risk", text: "当前语言说明高危命令、跨目录和临时文件读写、Skills、网络、误删与泄漏风险。\(cancel) 与 \(confirm) 按钮清晰，无截断。")
            ]), "04-full-risk.png")
            try checkWaiting()
            try await session.visualClick("点击确认框「\(cancel)」")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "cancelled", text: "确认框关闭，原 \(tools[0]) 审批与人工问题仍在，「\(open)」可再次点击，没有生效标记。")
            ]), "05-full-cancelled.png")
            try checkWaiting()
            return "取消后没有 ACP 回执或授权记录"
        }

        try await session.step("本次授权放行等待中与新到的审批，保留原人工问题") {
            try await session.visualClick("再次点击右栏 Worker 的「\(open)」")
            try checkWaiting()
            try await session.visualClick("点击风险确认框「\(confirm)」")
            try await waitFor("两次 ACP 回执和执行流") {
                records("full_replies").count >= 2 && titles().filter { $0 == allowed }.count >= 2
            }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "active", text: "确认框和审批卡消失。右栏「\(active)」和「\(revoke)」同时可辨。执行流中能看到当前语言的自动批准记录，无原始键名。"),
                VisualCriterion(id: "question", text: "原人工问题仍等待回答，选项 A、B 均未选中，可提交或跳过，无重复表单。")
            ]), "06-full-active.png")
            try checkReplies(paused: false)
            return "仅为 \(tools) 各回传一次 allow_once，人工问题仍挂起"
        }

        try await session.step("一键撤权并暂停，确认没有恢复执行") {
            try await session.visualClick("点击右栏「\(revoke)」，不要点击普通暂停或恢复")
            try await waitFor("手动暂停落盘和撤权记录") {
                run()["pause_reason"] as? String == "staff.map_worker.pause_user" && titles().contains(revoked)
            }
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "paused", text: "右栏显示手动暂停，执行流可见撤权记录，开启标记与撤权按钮消失。审批卡和人工问题均已撤下，没有交卷、报错或恢复执行。")
            ]), "07-full-paused.png")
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
