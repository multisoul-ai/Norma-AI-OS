import AppKit
import E2EKit
import Fixtures
import Foundation

/// 粘贴横竖图、鼠标和键盘移除、窄栏长草稿、图文发送与带愿望的排队/停止。全程核对工作空间消息日志。
@MainActor
public enum StaffComposerImages {
    public nonisolated static let name = "staff-composer-images"
    public nonisolated static let englishName = "staff-composer-images-en"

    public static func run(_ session: Session, english: Bool = false) async throws {
        let project = "Atlas Desktop and Mobile Synchronization Preview"
        try await StaffComposer.withProject(session, english: english, name: "Composer Images", projectName: project) { app in
            try await session.step("空草稿、输入焦点和长项目名称") {
                try await app.open()
                try await app.save("01-empty")
                try await session.resize(width: 760, height: 780)
                try await app.save("01-empty-760")
                try await session.resize(width: 1280, height: 860)
                try await app.click(510, 754)
                try await app.save("01-focused")
                try await app.checkHint(342, 806, name: "01-add-hover", label: "添加图片或英文等价文字")
                try await app.click(400, 806)
                try await app.save("01-project-menu")
                try await session.visualClick("选择底栏项目菜单中的 Atlas Desktop 项目，不点中栏顶端的项目筛选器")
                try await app.click(510, 754)
                try await app.save("01-project-selected")
                return "选择长名称项目，首条消息将核对实际项目 ID"
            }

            try await session.step("粘贴竖图，移入和移出缩略图，再点击移除") {
                try await app.pasteImage(width: 120, height: 240, count: 1)
                try await app.save("02-image")
                try await app.hover(385, 675)
                try await app.save("02-hover")
                try await app.hover(510, 754)
                try await app.save("02-leave")
                try await app.hover(385, 675)
                try await session.visualClick("点击竖图预览右上角的移除叉号。核对叉号完全处于图片预览边界内，未遮挡其他控件")
                try await app.wait("已删除未发送的竖图文件") { try app.imagePaths().isEmpty }
                try await app.save("03-removed")
                guard try app.users().isEmpty else { throw E2EError.product("点击移除不应发送消息") }
                return "竖图已从草稿和磁盘移除，未创建消息"
            }

            let text = english
                ? "Review both images. " + String(repeating: "Keep the caption and both screenshots together. ", count: 3) + "END"
                : "请检查这两张图。" + String(repeating: "图文需要保留完整，不能超出消息气泡。", count: 3) + "END"
            try await session.step("键盘聚焦与移除最后一张图片，横竖图和长草稿在窄栏折行") {
                try await app.click(510, 754)
                try await app.pasteImage(width: 120, height: 240, count: 1)
                let portrait = try app.imagePaths()
                try await app.pasteImage(width: 320, height: 80, count: 2)
                try await session.shortcut(key: 48, modifiers: [0x38]) // Shift + Tab
                try await app.save("03-keyboard-focus")
                try await session.shortcut(key: 49, modifiers: []) // Space
                try await app.wait("只移除键盘聚焦的横图") { try app.imagePaths() == portrait }
                try await app.save("03-keyboard-removed")
                try await app.click(510, 754)
                try await app.pasteImage(width: 320, height: 80, count: 2)
                try await session.type(text)
                try await session.resize(width: 760, height: 780)
                // 760px 恰好保留左栏，实际中栏比隐藏左栏的 620px 窗更窄。追加的 10 行超过输入框高度上限。
                try await session.type((1...10).map { "\nLine \($0) — Keep this text visible." }.joined())
                try await app.save("04-overflow-760")
                // 保留左栏并把窗口缩矮，验证四图上限下仍能聚焦和移除末张，且发送栏在窗口内。
                let pair = Set(try app.imagePaths())
                try await app.pasteImage(width: 200, height: 200, count: 3)
                try await app.pasteImage(width: 90, height: 180, count: 4)
                try await session.resize(width: 760, height: 520)
                for remaining in [3, 2] {
                    try await session.shortcut(key: 48, modifiers: [0x38])
                    if remaining == 3 {
                        try session.save(try await session.visualCheck([
                            VisualCriterion(id: "short", text: "矮窗内四张方图同排，最后一张有移除焦点，末行 Line 10 和整个发送栏都可见。")
                        ]), "04-four-short.png")
                    }
                    try await session.shortcut(key: 49, modifiers: [])
                    try await app.wait("四图依次移除至 \(remaining) 张") { try app.imagePaths().count == remaining }
                }
                guard Set(try app.imagePaths()) == pair else { throw E2EError.product("应保留原始横竖两图") }
                // 项目筛选条会占用中栏高度，双图不应再撑满 120px 并挤掉底栏。
                try await app.click(406, 82)
                try await app.save("04-filtered-short")
                try await app.click(325, 82)
                try await session.resize(width: 760, height: 780)
                try await app.click(420, 640)
                try await session.selectAll()
                try await session.type(text)
                for width in [900, 1280] {
                    try await session.resize(width: CGFloat(width), height: 860)
                    try await app.save("04-draft-\(width)")
                }
                guard try app.users().isEmpty else { throw E2EError.product("删除附件、换行和缩放均不应提前发送草稿") }
                return "键盘只删除横图，重新粘贴双图后保留草稿"
            }
            try await session.step("回车发送图文消息并检查宽窄两种气泡") {
                try await session.shortcut(key: 36, modifiers: [])
                try await app.wait("首条图文回复完成") { try app.replies() == ["Done"] }
                let sent = try app.users()
                guard sent.count == 1, let first = sent.first, first.hasPrefix(text + "\n\n[[norma-images]]\n"),
                      first.hasSuffix("\n[[/norma-images]]"),
                      let refs = first.split(separator: "\n").dropLast().last,
                      let paths = try JSONSerialization.jsonObject(with: Data(refs.utf8)) as? [String],
                      paths.count == 2, Set(paths) == Set(try app.imagePaths()),
                      try app.records().first?["area_id"] as? String == app.area.id else {
                    throw E2EError.product("回车必须仅发送一条消息，且项目、正文和两个附件路径均精确匹配")
                }
                for width in [1280, 900] {
                    try await session.resize(width: CGFloat(width), height: 860)
                    try await session.scroll(xFraction: 0.5, yFraction: 0.4, deltaY: 3000)
                    try await app.save("05-sent-\(width)")
                }
                return "项目、正文和两个实际附件路径均匹配"
            }

            let wish = english
                ? "Review the desktop and mobile release checklist with the team before publishing the next preview build"
                : "在发布下一个预览版本前，和团队一起核对桌面端与移动端同步功能的全部上线验证清单"
            try await session.step("关联长标题愿望并点击圆形发送按钮") {
                try await session.resize(width: 1280, height: 860)
                try await app.click(100, 115)
                try await session.type(wish)
                try await session.shortcut(key: 36, modifiers: [])
                let wishesURL = app.workspace.appendingPathComponent("wishes.json")
                func wishID() -> String? {
                    guard let data = try? Data(contentsOf: wishesURL),
                          let rows = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]]
                    else { return nil }
                    return rows.first { $0["title"] as? String == wish }?["id"] as? String
                }
                try await app.wait("新增长标题愿望") { wishID() != nil }
                try await session.visualClick("点击左侧新建的长标题愿望行右侧 ⋯ 菜单")
                try await session.visualClick("点击愿望行菜单内的「交给 Norma」或对应英文项")
                try await app.save("06-attached-wish")
                try Data().write(to: app.root.appendingPathComponent("hold-reply"))
                let send = CGPoint(x: 775, y: 805)
                try await app.checkHint(send.x, send.y, name: "06-send-hover", label: "Enter 发送快捷键")
                try await session.press(local: send, on: try await session.capturePixels()) {
                    try session.save(try await session.capturePixels(), "06-send-pressed.png")
                }
                try await app.wait("第二轮等待首个回复分片") {
                    FileManager.default.fileExists(atPath: app.root.appendingPathComponent("waiting").path)
                }
                try await session.scroll(xFraction: 0.5, yFraction: 0.4, deltaY: -3000)
                try await app.save("06-button-sent")
                let sent = try app.users()
                guard sent.count == 2, sent.last == wish, let id = wishID(),
                      let intent = try app.records().last?["intent"] as? [String: Any],
                      intent["kind"] as? String == "attach_wish", intent["wish_id"] as? String == id else {
                    throw E2EError.product("发送按钮必须提交第二条消息，保留愿望标题及关联 ID")
                }
                return "发送按钮创建第二条消息，附带正确的愿望意图"
            }

            try await session.step("等待首字时继续排队，点击停止并恢复草稿") {
                let draft = "QUEUED • review the second image"
                // 显示停止键时，英文工具栏会换行，正文随之上移。
                try await session.visualClick("点击第二轮生成中输入框内的占位文字，避开下方的项目和模型按钮")
                try await session.type(draft)
                try await app.save("07-generating-draft")
                try await session.shortcut(key: 36, modifiers: [])
                try session.save(try await session.visualCheck([
                    VisualCriterion(id: "queue", text: "显示 1 条排队提示，正文已清空，停止按钮仍可见，没有第三条用户消息。")
                ]), "07-queued.png")
                guard try app.users().count == 2 else { throw E2EError.product("排队消息不应提前作为用户消息落盘") }
                try await app.click(741, 805)
                try await app.wait("停止第二轮") { try app.replies() == ["Done", "Stopped"] }
                try session.save(try await session.visualCheck([
                    VisualCriterion(id: "stop", text: "第二轮显示停止反馈，输入框回填完整草稿「\(draft)」。没有排队提示、停止按钮或第三条用户气泡。"),
                    VisualCriterion(id: "footer", text: "输入区左下角有加号及单行项目名，右下角有模型、强度和可用的圆形发送箭头。按钮与文字均在面板内且互不遮挡。")
                ]), "08-stopped.png")
                guard try app.users().count == 2 else { throw E2EError.product("已取消排队的草稿不能自动重发") }
                return "回复状态依次为 Done、Stopped，停止后仅保留两条已发送用户消息"
            }
        }
    }
}
