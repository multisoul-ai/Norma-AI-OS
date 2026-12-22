import AppKit
import E2EKit
import Fixtures
import Foundation

/// 两个输入框场景共用真实工作空间、隔离 ACP 与系统剪贴板。图片和消息均从 App 写入的目录读取。
@MainActor
struct StaffComposer {
    let session: Session
    let root: URL
    let area: AreaRow
    let language: String
    let workspace: URL
    let images: URL

    static func withProject(
        _ session: Session, english: Bool, name: String, projectName: String,
        run: (StaffComposer) async throws -> Void
    ) async throws {
        let root = try StaffComposerModelFixture.install()
        let previous = ProcessInfo.processInfo.environment
        let keys = ["ZDOTDIR", "NORMA_BRAIN_DIR"]
        defer {
            session.stop()
            for key in keys {
                if let value = previous[key] { setenv(key, value, 1) } else { unsetenv(key) }
            }
            try? FileManager.default.removeItem(at: root)
        }
        for key in keys { setenv(key, root.path, 1) }
        let language = english ? "en" : "zh-Hans"
        try session.launch(language: language)
        _ = try await session.capturePixels()
        let database = try session.databaseURL()
        session.stop()
        try Catalog.seedWorkspace(database: database, name: name)
        try Catalog.suppressFeatureGuide(database: database)
        let theme = previous["NORMA_COMPOSER_THEME"] ?? (english ? "ink-black" : "sapphire-night")
        try VoiceConfigurationFixture.theme(database: database, id: theme)
        let project = root.appendingPathComponent("Project")
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        try Catalog.seedArea(database: database, workspaceName: name, root: project, displayName: projectName)
        let catalog = try session.catalog()
        guard let area = catalog.areas.first(where: { $0.rootPath == project.path }) else {
            throw E2EError.env("未找到隔离工作空间的预置项目")
        }
        let hash = StaffKnowledgeMapShowcaseData.sha256Hex(area.workspaceId).prefix(16)
        let workspace = root.appendingPathComponent("workspaces/\(hash)")
        let images = database.deletingPathExtension().appendingPathExtension("mobile-images")
            .appendingPathComponent("desktop-ws_\(area.workspaceId)")
        let app = StaffComposer(session: session, root: root, area: area, language: language,
                                workspace: workspace, images: images)
        defer {
            if let output = session.output {
                for file in ["messages-0000.jsonl", "staff_preferences.json", "wishes.json"] {
                    try? FileManager.default.copyItem(at: workspace.appendingPathComponent(file),
                                                      to: output.appendingPathComponent(file))
                }
            }
        }
        try await run(app)
    }

    func open() async throws {
        try session.launch(language: language)
        // 与 CanvasCardPanes 使用相同的单工作空间首页和第一项目坐标。
        try await session.resize(width: 1280, height: 800)
        try await Task.sleep(nanoseconds: 1_500_000_000)
        try await click(500, 490)
        try await Task.sleep(nanoseconds: 850_000_000)
        try await click(125, 78)
        try await session.resize(width: 1280, height: 860)
        try await session.visualClick("点击画布底栏最左侧的 Norma 圆形头像进入幕僚模式")
        try await Task.sleep(nanoseconds: 800_000_000)
    }

    func click(_ x: CGFloat, _ y: CGFloat) async throws {
        try await session.click(local: CGPoint(x: x, y: y), on: try await session.capturePixels())
    }

    func hover(_ x: CGFloat, _ y: CGFloat) async throws {
        try await session.hover(local: CGPoint(x: x, y: y), on: try await session.capturePixels(), dwell: 150_000_000)
    }

    func save(_ name: String) async throws {
        try await Task.sleep(nanoseconds: 250_000_000)
        try session.save(try await session.capturePixels(), "\(name).png")
    }

    func checkHint(_ x: CGFloat, _ y: CGFloat, name: String, label: String) async throws {
        // 等待悬停延迟和组件淡入完成，避免将过渡中的半透明帧当成最终背景。
        try await session.hover(local: CGPoint(x: x, y: y), on: try await session.capturePixels(), dwell: 850_000_000)
        try session.save(try await session.visualCheck([
            VisualCriterion(id: name, text: "悬停提示显示\(label)，底色不透出编辑器文字，提示文字完整，触发按钮可见。")
        ]), "\(name).png")
    }

    func wait(_ label: String, until condition: () throws -> Bool) async throws {
        // 最长 20s 留给本地 ACP 冷启动，状态一落盘就继续。
        for _ in 0..<100 {
            if try condition() { return }
            try await Task.sleep(nanoseconds: 200_000_000)
        }
        try await save("composer-timeout")
        throw E2EError.product("超时仍未满足条件：\(label)")
    }

    func records() throws -> [[String: Any]] {
        try StaffFixture.records(workspace, "messages-0000.jsonl")
    }

    func messages() throws -> [[String: Any]] {
        try records().compactMap { $0["message"] as? [String: Any] }
    }

    func users() throws -> [String] {
        try messages().compactMap { ($0["User"] as? [String: Any])?["text"] as? String }
    }

    func replies() throws -> [String] {
        try messages().compactMap { ($0["Staff"] as? [String: Any])?["status"] as? String }
    }

    func imagePaths() throws -> [String] {
        guard FileManager.default.fileExists(atPath: images.path) else { return [] }
        return try FileManager.default.contentsOfDirectory(at: images, includingPropertiesForKeys: nil)
            .filter { ["png", "jpg"].contains($0.pathExtension) }.map(\.path)
    }

    func pasteImage(width: CGFloat, height: CGFloat, count: Int) async throws {
        let image = NSImage(size: NSSize(width: width, height: height))
        image.lockFocus()
        NSColor.white.setFill()
        NSRect(x: 0, y: 0, width: width, height: height).fill()
        NSColor.systemOrange.setFill()
        NSRect(x: 6, y: 6, width: width - 12, height: height - 12).fill()
        NSColor.systemBlue.setFill()
        NSRect(x: width / 4, y: height / 4, width: width / 2, height: height / 2).fill()
        // 居中裁切会隐藏长边两端，中央白圆可区分等比裁切和拉伸。
        let diameter = min(width, height) / 4
        NSColor.white.setFill()
        NSBezierPath(ovalIn: NSRect(x: (width - diameter) / 2, y: (height - diameter) / 2,
                                   width: diameter, height: diameter)).fill()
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
        clipboard.clearContents()
        let wrote = clipboard.setData(png, forType: .png)
        let changed = clipboard.changeCount
        defer {
            if clipboard.changeCount == changed {
                clipboard.clearContents()
                if !saved.isEmpty { clipboard.writeObjects(saved) }
            }
        }
        guard wrote else { throw E2EError.env("无法写入剪贴板 PNG") }
        try await session.shortcut(key: 9, modifiers: [0x37])
        try await wait("上传后有 \(count) 张图片") { try imagePaths().count == count }
        try await Task.sleep(nanoseconds: 300_000_000)
    }
}
