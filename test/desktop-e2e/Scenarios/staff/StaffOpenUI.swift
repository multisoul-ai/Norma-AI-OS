import E2EKit
import Fixtures
import Foundation

@MainActor
public enum StaffOpenUI {
    public nonisolated static let name = "staff-openui"

    public static func run(_ session: Session) async throws {
        guard let data = session.dataRoot else { throw E2EError.env("缺少隔离目录") }
        let home = data.appendingPathComponent("home")
        let brain = home.appendingPathComponent(".norma/brain")
        let old = ProcessInfo.processInfo.environment["NORMA_BRAIN_DIR"]
        defer {
            session.stop()
            if let old { setenv("NORMA_BRAIN_DIR", old, 1) } else { unsetenv("NORMA_BRAIN_DIR") }
        }
        try FileManager.default.createDirectory(at: brain, withIntermediateDirectories: true)
        setenv("NORMA_BRAIN_DIR", brain.path, 1)
        try session.launch(language: "zh-Hans", homeDirectory: home)
        _ = try await session.capturePixels()
        session.stop()
        let db = try session.databaseURL()
        try Catalog.suppressFeatureGuide(database: db)
        var originals = [URL: Data]()
        for name in ["Atlas", "Nova"] {
            let project = data.appendingPathComponent(name)
            try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
            try ContentFixture.git(project, ["init", "-q"])
            try Catalog.seedWorkspace(database: db, name: name)
            try Catalog.seedArea(database: db, workspaceName: name, root: project, displayName: "\(name) QA")
            guard let ws = try session.catalog().workspaces.first(where: { $0.name == name }) else {
                throw E2EError.env("找不到隔离工作空间")
            }
            let file = try StaffOpenUIFixture.install(root: brain, workspace: ws.id, empty: name == "Nova")
            originals[file] = try Data(contentsOf: file)
        }

        func check(_ id: String, _ text: String) async throws {
            let frame = try await session.visualCheck([VisualCriterion(id: id, text: text)])
            try session.save(frame, "\(id).png")
        }

        func enter(_ name: String) async throws {
            try await session.visualClick("进入 \(name) 工作空间")
            try await session.visualClick("进入 \(name) QA 项目")
            try await session.visualClick("点击底栏最左侧圆形幕僚头像进入幕僚")
        }

        func panels(_ mode: String, empty: Bool) async throws {
            let types = [("report", "冒烟检查", "通过 3、失败 1、未覆盖 2"),
                         ("comparison", "离线阅读方案", "三项方案并列，推荐、备选、暂缓清晰可辨"),
                         ("progress", "工作空间迁移", "完成比例 2 / 4，进度条一半")]
            for (kind, title, criterion) in types {
                let prefix = "\(mode)-\(kind)"
                let before = try await session.nativeWindows().map(\.number)
                try await session.visualClick("点击「\(title)」摘要内的打开面板或 Open panel")
                guard let panel = try await session.nativeWindows().first(where: {
                    !before.contains($0.number) && $0.width >= 355 && $0.height >= 300
                }) else { throw E2EError.product("未打开独立面板 \(prefix)") }
                try await session.selectNativeWindow(panel.number)
                let goal = empty ? "明确显示无内容，没有计数或完成比例" : criterion
                try await check(prefix, "\(mode) 阅读窗，模拟标识、标题、返回按钮清楚；\(goal)，无操作控件或截断。")
                try await session.resize(width: 370, height: 472)
                try await Task.sleep(nanoseconds: 450_000_000)
                let narrow = try await session.capturePixels()
                guard narrow.windowFrame.width <= 380 else { throw E2EError.product("阅读窗未缩窄") }
                try session.save(narrow, "\(prefix)-narrow.png")
                if !empty {
                    session.appKitInputOverride = true
                    defer { session.appKitInputOverride = false }
                    try await session.click(local: CGPoint(x: 100, y: 230), on: narrow)
                    try await session.shortcut(key: 49, modifiers: [])
                    try await Task.sleep(nanoseconds: 700_000_000)
                    try session.save(try await session.capturePixels(), "\(prefix)-scroll.png")
                }
                let frame = try await session.capturePixels()
                do {
                    try await session.click(local: CGPoint(x: frame.windowFrame.width - 54, y: 22), on: frame)
                } catch {
                    // MouseUp closes the selected window synchronously, so it may never
                    // paint an ACK frame. Verify both window identities without retrying.
                    let reason = String(describing: error)
                    guard reason.contains("phase=up"),
                          reason.contains("E2E frame barrier: window unavailable"),
                          try await !session.nativeWindows().contains(where: { $0.number == panel.number })
                    else { throw error }
                }
                try await session.selectNativeWindow(nil)
                let after = try await session.nativeWindows().map(\.number)
                guard !after.contains(panel.number), Set(before).isSubset(of: Set(after)) else {
                    throw E2EError.product("返回时面板未关闭或原窗口丢失")
                }
            }
        }

        func details(_ mode: String) async throws {
            try await session.visualClick("点击工作空间迁移下的查看文本")
            let chat = try await session.capturePixels()
            try await session.scroll(local: CGPoint(x: chat.windowFrame.width * 0.6, y: 500), pixels: -1100, on: chat)
            try await check("\(mode)-expanded", "已展开迁移明细，长文折行，仍可收起。")
            try await session.visualClick("点击收起文本")
            try session.save(try await session.capturePixels(), "\(mode)-collapsed.png")
        }

        try await session.step("中文深色与浅色阅读，窄窗折行、滚动和返回") {
            try VoiceConfigurationFixture.theme(database: db, id: "ink-black")
            try session.launch(language: "zh-Hans", homeDirectory: home)
            try await session.resize(width: 1060, height: 858)
            try await enter("Atlas")
            try await check("chat-dark", "Markdown 加粗正文和三个原生摘要依次可读，模拟数据、打开面板、文本和浅色操作可见。")
            try await panels("dark", empty: false)
            try await details("dark")
            try await session.visualClick("点击浅色，切换 OpenUI 阅读外观")
            try await check("chat-light", "三张浅色原生摘要在真实对话中可读，文本已收起，按钮清楚。")
            try await panels("light", empty: false)
            try await details("light")
            try await session.visualClick("点击对话底部的幕僚输入框")
            try await session.type("draft QA")
            try await check("returned", "面板关闭后对话可继续输入，输入框显示 draft QA，未发送。")
            session.stop()
            return "三种只读面板分别打开两次并返回"
        }
        try await session.step("英文重启回放、切换工作空间与异常降级") {
            try session.launch(language: "en", homeDirectory: home)
            try await session.resize(width: 1060, height: 858)
            try await enter("Atlas")
            guard try await !session.nativeWindows().contains(where: { $0.width >= 355 && $0.width < 900 && $0.height >= 300 }) else {
                throw E2EError.product("历史回放自行打开窗口")
            }
            try await check("replay", "重启后三个摘要可见，英文界面未自动弹出面板，原消息标题保留。")
            let before = try await session.nativeWindows().map(\.number)
            try await session.visualClick("点击工作空间迁移下的 Open panel")
            guard let other = try await session.nativeWindows().first(where: {
                !before.contains($0.number) && $0.width >= 355 && $0.height >= 300
            }) else {
                throw E2EError.product("重启后未能重新打开面板")
            }
            try await session.selectNativeWindow(other.number)
            try await check("reopened", "英文重启后从工作空间迁移重新打开，进度仍为 2 / 4，Mock data、Back to chat 和四项状态清楚。")
            try await session.selectNativeWindow(nil)
            try await session.visualClick("点击原窗口左上角 Atlas 下拉，打开工作空间菜单")
            try await session.visualClick("点击工作空间菜单里的 Nova，保留在幕僚页")
            try await check("fallback", "左上角切换至 Nova，显示 Nova QA、三种空态和非法操作的可读文本，无执行入口和 Atlas 计数。")
            guard try await !session.nativeWindows().contains(where: { $0.number == other.number }) else {
                throw E2EError.product("切换工作空间后旧面板仍存在")
            }
            try await panels("empty-dark", empty: true)
            try await session.visualClick("点击 Light 切换阅读外观")
            try await check("fallback-light", "三个浅色空摘要标为 Mock data，非法操作依旧为纯文本，不含执行按钮。")
            try await panels("empty-light", empty: true)
            session.stop()
            for (url, bytes) in originals {
                guard try Data(contentsOf: url) == bytes else { throw E2EError.product("回放改写了消息日志") }
            }
            return "两个工作空间的消息日志均逐字节不变"
        }
    }
}
