import AppKit
import E2EKit
import Fixtures
import Foundation

/// 首条回复后保留两行草稿和附件，用键盘选择 4 档、2 档和无强度的模型，最后重启验证空目录。
@MainActor
public enum StaffComposerModelMenu {
    public nonisolated static let name = "staff-composer-model-menu"
    public nonisolated static let englishName = "staff-composer-model-menu-en"

    public static func run(_ session: Session, english: Bool = false) async throws {
        try await StaffComposer.withProject(session, english: english, name: "Model Menu WS", projectName: "E2E Project") { app in
            let defaultModel = english ? "Default model" : "默认模型"
            let defaultEffort = english ? "Default effort" : "默认强度"
            let hello = english ? "Hello Staff" : "你好幕僚"

            // 方向键在当前勾选项基础上循环，避免依赖菜单折行后各行的高度。
            func choose(_ direction: CGKeyCode, model: String?, effort: String? = nil) async throws {
                try await session.shortcut(key: direction, modifiers: [])
                try await session.shortcut(key: 36, modifiers: [])
                try await app.wait("保存模型 \(model ?? defaultModel) 和强度 \(effort ?? defaultEffort)") {
                    guard let prefs = StaffComposerModelFixture.workspacePreferences(app.root),
                          let backends = prefs["by_backend"] as? [String: Any] else { return false }
                    guard let model else { return backends["opencode"] == nil }
                    let saved = backends["opencode"] as? [String: Any]
                    return saved?["model"] as? String == model && saved?["effort"] as? String == effort
                }
            }

            try await session.step("在已有回复后准备图片附件与两行未发送草稿") {
                try await app.open()
                try await app.click(510, 754)
                try await session.type(hello)
                try await session.shortcut(key: 36, modifiers: [])
                try await app.wait("首条消息已完成") { try app.replies() == ["Done"] }
                try await app.click(510, 754)
                try await app.pasteImage(width: 120, height: 90, count: 1)
                try await session.type(english ? "Draft line 1" : "未发送草稿第一行")
                try await session.shortcut(key: 36, modifiers: [0x38])
                try await session.type(english ? "Draft line 2 keep intact" : "未发送草稿第二行保留完整")
                try session.save(try await session.visualCheck([
                    VisualCriterion(id: "default-bar-with-draft", text: "中栏显示首条幕僚回复，底部输入框有橙蓝缩略图和两行未发送草稿。左下角是加号、项目选择器，右侧依次为「\(defaultModel)」「\(defaultEffort)」和圆形发送箭头，没有裁切或重叠。")
                ]), "01-default-with-draft.png")
                return "首条回复已完成，已粘贴单图并使用 Shift + Enter 输入两行草稿"
            }

            try await session.step("展开模型并用键盘选择 GPT-5.4 和最高推理强度") {
                try await app.click(english ? 615 : 650, 806)
                try await app.save("02-model-menu-open-wrap")
                try await choose(125, model: "gpt-5.4") // 默认 → 第一项
                try await app.click(726, 806)
                try await app.save("03-effort-menu-open")
                try await choose(126, model: "gpt-5.4", effort: "xhigh") // 默认 → 最后一项
                try await app.save("04-selected-gpt54-xhigh")
                return "已先后落盘 GPT-5.4 和 xhigh"
            }

            try await session.step("切到长名称模型，核对强度联动复位和 Esc 关闭") {
                try await app.click(english ? 643 : 680, 806)
                try await Task.sleep(nanoseconds: 250_000_000)
                try await choose(125, model: "gpt-5.4-long-preview")
                try await app.click(726, 806)
                try await app.save("05-long-model-linked-efforts")
                try await session.shortcut(key: 53, modifiers: [])
                try await app.save("05-esc-closed")
                return "已保存两档模型，xhigh 覆写已清除"
            }

            try await session.step("620 × 780 窄窗展开长名称菜单并点击外部关闭") {
                try await session.resize(width: 620, height: 780)
                try await Task.sleep(nanoseconds: 350_000_000)
                try await app.checkHint(410, 726, name: "06-narrow-model-hint", label: "选择模型或英文等价文字")
                try await app.click(410, 726)
                try session.save(try await session.visualCheck([
                    VisualCriterion(id: "narrow-column-open", text: "长名称模型菜单向上展开，勾选 GPT-5.4 Ultra Extended Reasoning Preview，长名称在菜单中完整折行，触发器有省略号。底部按钮及菜单均在窗口内，浮层不透字，展开时没有残留悬停提示。")
                ]), "06-narrow-column-menu.png")
                try await app.click(285, 220)
                try await app.save("06-outside-closed")
                return "窄栏超长名称可完整查看，已点击聊天区关闭菜单"
            }

            try await session.step("选择无强度模型，再恢复默认模型与默认强度") {
                try await session.resize(width: 1280, height: 860)
                try await Task.sleep(nanoseconds: 350_000_000)
                try await app.click(635, 806)
                try await Task.sleep(nanoseconds: 250_000_000)
                try await choose(125, model: "gpt-fast-no-effort")
                try await app.save("07-effort-hidden")
                // 强度隐藏时，模型触发器移到发送按钮左侧。
                try await app.click(710, 806)
                try await Task.sleep(nanoseconds: 250_000_000)
                try await choose(125, model: nil) // 最后一项 → 默认
                try await app.save("08-restored-default")
                guard try app.users() == [hello], try app.replies() == ["Done"], try app.imagePaths().count == 1 else {
                    throw E2EError.product("菜单操作不能误发草稿、清除原回复或删除草稿附件")
                }
                return "无强度模型生效后恢复默认，覆写已清除，历史和附件保留"
            }

            try await session.step("重启加载空能力目录，打开模型菜单并确认默认项") {
                session.stop()
                try StaffComposerModelFixture.setEmptyCatalog(app.root, empty: true)
                try await app.open()
                try await app.click(710, 806)
                try session.save(try await session.visualCheck([
                    VisualCriterion(id: "empty-catalog-menu", text: "输入栏模型菜单顶部「\(defaultModel)」带勾选，分隔线下方显示清晰的空态说明。底栏无强度按钮，项目和发送按钮仍然可见。")
                ]), "09-empty-catalog-menu.png")
                try await session.shortcut(key: 36, modifiers: [])
                try await app.save("09-empty-closed")
                guard try app.users() == [hello] else { throw E2EError.product("确认空目录默认项不能提交消息") }
                return "空目录默认项可确认，原会话未新增消息"
            }
            try await session.step("长名称项目列表用方向键滚至末项再回到首项") {
                let database = try session.databaseURL()
                session.stop()
                // 八个双行项目超过 280px 菜单高度，必须滚动才能看完。
                for index in 1...8 {
                    let project = app.root.appendingPathComponent("Project-\(index)")
                    try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
                    try Catalog.seedArea(database: database, workspaceName: "Model Menu WS", root: project,
                                         displayName: "Atlas Desktop and Mobile Synchronization Preview \(index)")
                }
                try await app.open()
                try await app.click(400, 806)
                try await app.save("10-project-list")
                try await session.shortcut(key: 126, modifiers: [])
                try await app.save("10-project-end")
                try await session.shortcut(key: 125, modifiers: [])
                try await session.shortcut(key: 125, modifiers: [])
                try await session.shortcut(key: 36, modifiers: [])
                try await app.save("10-project-selected")
                guard try app.users() == [hello] else { throw E2EError.product("切换项目不能误发消息") }
                return "项目列表滚动与选择后消息数量未变"
            }
        }
    }
}
