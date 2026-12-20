import AppKit
import E2EKit
import Fixtures
import Foundation

/// 验收幕僚输入栏底部模型与推理强度双上弹菜单：
/// 默认态、开合、当前勾选、模型-强度联动、不支持则隐藏强度、超长名称截断与多行折行、
/// 窄栏布局、Esc/点外关闭、恢复默认、保留草稿/附件/回复以及空态（双语与双深色主题）。
@MainActor
public enum StaffComposerModelMenu {
    public nonisolated static let name = "staff-composer-model-menu"
    public nonisolated static let englishName = "staff-composer-model-menu-en"

    public static func run(_ session: Session, english: Bool = false) async throws {
        let root = try StaffComposerModelFixture.install()
        var project: URL?
        let keys = ["ZDOTDIR", "NORMA_BRAIN_DIR"]
        let previous = Dictionary(uniqueKeysWithValues: keys.map { ($0, ProcessInfo.processInfo.environment[$0]) })
        defer {
            session.stop()
            for key in keys {
                if let value = previous[key] ?? nil { setenv(key, value, 1) } else { unsetenv(key) }
            }
            for path in [root, project].compactMap({ $0 }) {
                try? FileManager.default.removeItem(at: path)
            }
        }
        setenv("ZDOTDIR", root.path, 1)
        setenv("NORMA_BRAIN_DIR", root.path, 1)

        let language = english ? "en" : "zh-Hans"
        let themeID = english ? "sapphire-night" : "ink-black"
        let wsName = "Model Menu WS"
        try session.launch(language: language)
        _ = try await session.capturePixels()
        let database = try session.databaseURL()
        guard let dataRoot = session.dataRoot else { throw E2EError.env("缺少隔离数据根目录") }
        session.stop()
        try Catalog.seedWorkspace(database: database, name: wsName)
        try Catalog.suppressFeatureGuide(database: database)
        try VoiceConfigurationFixture.theme(database: database, id: themeID)
        project = try CanvasProjectFixture.install(dataRoot: dataRoot, workspaceName: wsName)
        try session.launch(language: language)
        try await session.resize(width: 1320, height: 840)

        let defaultModel = english ? "Default model" : "默认模型"
        let defaultEffort = english ? "Default effort" : "默认强度"
        let xhighLabel = english ? "Extra High" : "极高"

        try await session.step("进入幕僚、生成首条回复并准备多行草稿与图片附件，核对默认双触发器") {
            try await session.visualClick("点击 \(wsName) 工作空间卡片进入")
            try await session.visualClick("点击 E2E Project 项目进入画布")
            try await session.visualClick("点击底栏最左侧的浅紫发圆形头像进入幕僚模式")
            // 先发送一条消息产生当前可见回复，确保后续切模型不清空对话回复。
            try await session.visualClick("点击中间底部消息输入框的文字输入区域")
            try await session.type(english ? "Hello Staff" : "你好幕僚")
            try await session.shortcut(key: 36, modifiers: [])
            _ = try await session.visualCheck([
                VisualCriterion(
                    id: "reply-visible",
                    text: "中间对话区已出现一条用户消息以及 Norma 幕僚的文字回复；且输入栏左下角出现「\(defaultModel)」和「\(defaultEffort)」两个紧凑胶囊按钮。如果回复或模型能力仍在加载，判 wait。"
                )
            ])
            // 写入多行草稿 + 真实粘贴一张图片附件，全程核对保留。
            try await session.visualClick("点击中间底部消息输入框的文字输入区域")
            try await pasteImage(session, width: 120, height: 90)
            try await session.type(english ? "Draft line 1" : "未发送草稿第一行")
            try await session.shortcut(key: 36, modifiers: [0x38])
            try await session.type(english ? "Draft line 2 keep intact" : "未发送草稿第二行保留完整")
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "default-bar-with-draft",
                    text: "输入框内保留橙蓝图片缩略图与两行未发送草稿，上方对话流保留刚才的幕僚回复；底部左侧并排显示「+」「\(defaultModel)」「\(defaultEffort)」与项目胶囊，右侧发送箭头完整无重叠。"
                )
            ]), "01-default-with-draft.png")
            return "默认双胶囊触发器、多行草稿、图片附件与已有回复均就绪"
        }

        try await session.step("打开模型上弹菜单，核对上弹方向、默认勾选与超长名称多行折行") {
            try await session.visualClick("点击输入框左下角的「\(defaultModel)」胶囊按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "model-menu-open-wrap",
                    text: "在「\(defaultModel)」按钮正上方弹出不透明圆角菜单：「\(defaultModel)」位于顶部并带右侧勾选标记；下方可见 GPT-5.4、超长名称的 GPT-5.4 Ultra Extended Reasoning Preview...（自然折成多行且未超出菜单右边缘或与勾选区重叠）以及 GPT Fast Instant。菜单未裁切出窗口。"
                )
            ]), "02-model-menu-open-wrap.png")
            return "模型上弹菜单位置、默认勾选与超长名多行折行正常"
        }

        try await session.step("选中 GPT-5.4 后打开强度上弹菜单并选择 \(xhighLabel)") {
            try await session.visualClick("点击模型上弹菜单中短名称的「GPT-5.4」选项（不要点超长名称项）")
            try await Task.sleep(nanoseconds: 300_000_000)
            try await session.visualClick("点击输入框底部「GPT-5.4」右侧的「\(defaultEffort)」胶囊按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "effort-menu-4-levels",
                    text: "「GPT-5.4」胶囊呈选中高亮色；在「\(defaultEffort)」按钮正上方弹出强度菜单，顶部「\(defaultEffort)」带勾选标记，下方依次列出 4 个档位（含 \(xhighLabel)），层级清晰无裁切。"
                )
            ]), "03-effort-menu-open.png")
            try await session.visualClick("点击强度上弹菜单最底部的「\(xhighLabel)」选项")
            try await Task.sleep(nanoseconds: 450_000_000)
            let saved = StaffComposerModelFixture.workspacePreferences(root)
            let pref = (saved?["by_backend"] as? [String: Any])?["opencode"] as? [String: Any]
            guard pref?["model"] as? String == "gpt-5.4",
                  pref?["effort"] as? String == "xhigh" else {
                throw E2EError.product("选中 GPT-5.4 与 \(xhighLabel) 后未正确落盘 staff_preferences.json：\(String(describing: saved))")
            }
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "selected-gpt54-xhigh",
                    text: "强度菜单已关闭；输入栏底部显示「GPT-5.4」和「\(xhighLabel)」两个选中态胶囊；两行草稿、图片缩略图及上方幕僚回复均完整保留。"
                )
            ]), "04-selected-gpt54-xhigh.png")
            return "模型与强度选择生效、已落盘并保留草稿、附件和回复"
        }

        try await session.step("切到超长名称 2 档模型，核对联动复位强度、截断触发器与 Esc 关闭") {
            try await session.visualClick("点击输入框底部的「GPT-5.4」胶囊按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            try await session.visualClick("点击模型菜单中多行折行的超长名称项「GPT-5.4 Ultra Extended Reasoning Preview...」")
            try await Task.sleep(nanoseconds: 350_000_000)
            try await session.visualClick("点击输入框底部超长模型名胶囊右侧的「\(defaultEffort)」胶囊按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "long-model-linked-2-efforts",
                    text: "模型胶囊以单行省略号截断显示「GPT-5.4 Ultra...」未挤压右侧控件；强度已自动从「\(xhighLabel)」复位为「\(defaultEffort)」；展开的强度菜单仅包含 2 个档位（不包含 \(xhighLabel)），「\(defaultEffort)」带勾选。两行草稿、图片附件和上方幕僚回复完整保留。"
                )
            ]), "05-long-model-linked-efforts.png")
            // Esc 关闭菜单并核对菜单实际消失。
            try await session.shortcut(key: 53, modifiers: [])
            try await Task.sleep(nanoseconds: 250_000_000)
            _ = try await session.visualCheck([
                VisualCriterion(
                    id: "esc-closed-effort-menu",
                    text: "按 Esc 后强度上弹菜单已完全关闭消失，输入栏底部仍保留超长模型名胶囊和「\(defaultEffort)」胶囊，草稿与图片缩略图不变。"
                )
            ])
            return "超长名模型切换后强度自动联动复位且 Esc 关闭正常"
        }

        try await session.step("窄栏 620×780 下检查长模型名、多行草稿、上弹菜单与点外关闭") {
            try await session.resize(width: 620, height: 780)
            try await Task.sleep(nanoseconds: 350_000_000)
            try await session.visualClick("点击输入框底部以「GPT-5.4 Ultra」开头的模型胶囊按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "narrow-column-open",
                    text: "620px 窄窗下输入框底部控件自动适配无水平溢出，右侧发送箭头完整可见；向上弹出的不透明模型菜单完整留在窗口边界内，当前选中的超长名称项带右侧勾选且多行折行清晰（浮层按预期遮挡其后方部分草稿/缩略图属正常表现，无透字或裁切）。"
                )
            ]), "06-narrow-column-menu.png")
            // 点外关闭菜单（点击对话区顶部空白处）并核对关闭。
            try await session.visualClick("点击窗口中上部对话消息区的空白背景区域以关闭上弹菜单")
            try await Task.sleep(nanoseconds: 250_000_000)
            _ = try await session.visualCheck([
                VisualCriterion(
                    id: "outside-click-closed-menu",
                    text: "点击外部空白区后模型上弹菜单已完全关闭消失，底部仍选中超长名称模型，且两行草稿与橙蓝图片缩略图完整可见无缺失。"
                )
            ])
            return "窄栏布局与点外关闭正常"
        }

        try await session.step("切到不支持强度的模型隐藏强度按钮，再恢复默认还原双按钮") {
            try await session.resize(width: 1320, height: 840)
            try await Task.sleep(nanoseconds: 300_000_000)
            try await session.visualClick("点击输入框底部以「GPT-5.4 Ultra」开头的模型胶囊按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            try await session.visualClick("点击模型上弹菜单最底部的「GPT Fast Instant」选项")
            try await Task.sleep(nanoseconds: 300_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "effort-hidden-unsupported",
                    text: "输入栏底部模型胶囊显示「GPT Fast Instant」，右侧不再显示「\(defaultEffort)」/强度按钮（已隐藏）；两行草稿、图片缩略图及上方幕僚回复完整保留。"
                )
            ]), "07-effort-hidden.png")

            try await session.visualClick("点击输入框底部的「GPT Fast Instant」胶囊按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            try await session.visualClick("点击模型上弹菜单顶部的「\(defaultModel)」选项恢复默认")
            try await Task.sleep(nanoseconds: 450_000_000)
            let restoredPrefs = StaffComposerModelFixture.workspacePreferences(root)
            let restoredBackend = (restoredPrefs?["by_backend"] as? [String: Any])?["opencode"]
            guard restoredBackend == nil else {
                throw E2EError.product("恢复默认后 staff_preferences.json 仍残留 opencode 覆写：\(String(describing: restoredPrefs))")
            }
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "restored-default",
                    text: "输入栏底部恢复为「\(defaultModel)」和「\(defaultEffort)」两个默认态胶囊；两行草稿、图片缩略图及上方幕僚回复仍完整保留。"
                )
            ]), "08-restored-default.png")
            return "不支持强度时隐藏、恢复默认后还原双按钮并清空覆写，且草稿/附件/回复全程保留"
        }

        try await session.step("空能力目录空态：隐藏强度，展开模型菜单展示默认项与空态说明且可点击默认关闭") {
            session.stop()
            try StaffComposerModelFixture.setEmptyCatalog(root, empty: true)
            try session.launch(language: language)
            try await session.resize(width: 1320, height: 840)
            try await session.visualClick("点击 \(wsName) 工作空间卡片进入")
            try await session.visualClick("点击 E2E Project 项目进入画布")
            try await session.visualClick("点击底栏最左侧的浅紫发圆形头像进入幕僚模式")
            try await Task.sleep(nanoseconds: 800_000_000)
            try await session.visualClick("点击输入框左下角的「\(defaultModel)」胶囊按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "empty-catalog-menu",
                    text: "输入栏底部仅显示「\(defaultModel)」胶囊且隐藏了强度胶囊；向上弹出的菜单顶部「\(defaultModel)」带勾选标记，分隔线下方显示清晰的空态说明文案（无空白破损或报错溢出）。"
                )
            ]), "09-empty-catalog-menu.png")
            try await session.visualClick("点击空态模型菜单顶部的「\(defaultModel)」选项")
            try await Task.sleep(nanoseconds: 250_000_000)
            _ = try await session.visualCheck([
                VisualCriterion(
                    id: "empty-catalog-closed",
                    text: "空态菜单已正常关闭，无报错提示横幅，输入栏底部仍保留「\(defaultModel)」胶囊且隐藏强度胶囊。"
                )
            ])
            return "空态下隐藏强度、清晰展示默认项与空态提示且交互无报错"
        }
    }

    private static func pasteImage(_ session: Session, width: CGFloat, height: CGFloat) async throws {
        let image = NSImage(size: NSSize(width: width, height: height))
        image.lockFocus()
        NSColor.white.setFill()
        NSRect(x: 0, y: 0, width: width, height: height).fill()
        NSColor.systemOrange.setFill()
        NSRect(x: 6, y: 6, width: width - 12, height: height - 12).fill()
        NSColor.systemBlue.setFill()
        NSRect(x: width / 4, y: height / 4, width: width / 2, height: height / 2).fill()
        image.unlockFocus()
        guard let tiff = image.tiffRepresentation,
              let png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]) else {
            throw E2EError.env("无法生成剪贴板 PNG 夹具")
        }
        let clipboard = NSPasteboard.general
        let saved = (clipboard.pasteboardItems ?? []).map { item in
            let copy = NSPasteboardItem()
            for type in item.types { if let data = item.data(forType: type) { copy.setData(data, forType: type) } }
            return copy
        }
        defer { clipboard.clearContents(); if !saved.isEmpty { clipboard.writeObjects(saved) } }
        clipboard.clearContents()
        clipboard.setData(png, forType: .png)
        try await session.shortcut(key: 9, modifiers: [0x37])
    }
}
