import E2EKit
import Fixtures
import Foundation

@MainActor
public enum CanvasCardPanes {
    public nonisolated static let name = "canvas-card-panes"

    public static func run(_ session: Session) async throws {
        guard session.visualReview else { throw E2EError.env("canvas-card-panes 需要 --visual") }
        let workspace = "PaneCheck"
        var project: URL?
        defer {
            session.stop()
            if let project { try? FileManager.default.removeItem(at: project) }
        }
        try await session.step("从隔离空画布检查间距与分屏可用性") {
            try session.launch(language: "zh-Hans")
            let database = try session.databaseURL()
            _ = try await session.waitCatalog(timeout: 20) { _ in FileManager.default.fileExists(atPath: database.path) }
            session.stop()
            guard let data = session.dataRoot else { throw E2EError.env("缺少数据目录") }
            try Catalog.seedWorkspace(database: database, name: workspace)
            try Catalog.suppressFeatureGuide(database: database)
            try VoiceConfigurationFixture.theme(database: database, id: "ink-black")
            project = try CanvasProjectFixture.install(dataRoot: data, workspaceName: workspace)
            try await open(session, language: "zh-Hans")
            try await click(session, 368, 752)
            try await check(session, "empty", "中文布局菜单默认 24 px，分屏按钮禁用，卡片尺寸与重排入口可见，文字无重叠")
            return "空画布与布局菜单"
        }
        try await session.step("在右侧创建独立终端并再次向下分屏") {
            try await session.shortcut(key: 53, modifiers: [])
            let frame = try await session.capturePixels()
            try await session.click(local: CGPoint(x: frame.windowFrame.width / 2, y: frame.windowFrame.height - 38), on: frame)
            try await session.selectAll()
            try await typeLine(session, "/terminal")
            try await typeLine(session, "exec /bin/zsh -f")
            try await typeLine(session, "printf 'LEFT%0120dEND\\n' 1")
            try await click(session, 368, 752)
            try await click(session, 572, 496)
            try await session.shortcut(key: 36, modifiers: [])
            try await typeLine(session, "printf 'UPPER%s\\n' RIGHT")
            try await check(session, "right", "两张终端左右等宽，左侧保留 LEFT 长输出，右侧输出 UPPERRIGHT")
            try await click(session, 368, 752)
            try await click(session, 708, 496)
            try await session.shortcut(key: 36, modifiers: [])
            try await typeLine(session, "printf 'LOWER%s\\n' RIGHT")
            try await check(session, "panes", "左侧单张终端的长输出从 LEFT 折行至 1END，右上和右下分别输出 UPPERRIGHT、LOWERRIGHT，菜单收起，卡片不重叠")
            return "右分再下分，三个独立输入目标"
        }
        try await session.step("关闭右下终端，确认同列补位后再次分屏") {
            try await session.shortcut(key: 2, modifiers: [0x37])
            try await check(session, "closed", "仅剩两张等宽等高终端，左侧保留 LEFT 至 1END，右侧 UPPERRIGHT 占满原来上下两格，LOWERRIGHT 消失")
            try await click(session, 960, 200)
            try await click(session, 368, 752)
            try await click(session, 708, 496)
            try await session.shortcut(key: 36, modifiers: [])
            try await typeLine(session, "printf 'REOPEN%s\\n' ED")
            try await check(session, "reopened", "右侧再次上下分屏，右上保留 UPPERRIGHT，右下新终端收到输入并输出 REOPENED")
            return "关闭补位与重新分屏"
        }
        try await session.step("间距每次变化 4 px，到达上下限后再点一次") {
            try await click(session, 368, 752)
            for _ in 0..<7 { try await click(session, 679, 438) }
            try await check(session, "minimum", "从 24 px 连减七次后停在 0 px，减号禁用，三个分区边界相接且内容不重叠")
            for _ in 0..<13 { try await click(session, 761, 438) }
            try await check(session, "maximum", "从 0 px 连加十三次后停在 48 px，加号禁用，横纵间距明显变大，仍为左一右二")
            for _ in 0..<7 { try await click(session, 679, 438) }
            try await check(session, "spacing", "菜单仍然打开，卡片间距为 20 px，背景保留三个分区，显示恢复网格布局")
            return "间距上下限和连续调整"
        }
        try await session.step("重启后检查分区与间距并恢复网格") {
            session.stop()
            try VoiceConfigurationFixture.theme(database: session.databaseURL(), id: "sapphire-night")
            try await open(session, language: "en")
            try await session.visualClick("确认重启后仍为左一右二的三张终端，定位底部输入框左侧布局按钮")
            try await check(session, "restored", "英文菜单 Card spacing 20 px，Split right、Split down 和 Return to grid 完整可见")
            try await click(session, 640, 689)
            try await check(session, "grid", "菜单关闭，三张终端恢复为一行等宽三列，无细条或遮挡")
            return "中英双主题、持久化及恢复网格"
        }
    }

    private static func open(_ session: Session, language: String) async throws {
        try session.launch(language: language)
        try await session.resize(width: 1280, height: 800)
        try await Task.sleep(nanoseconds: 1_500_000_000)
        try await click(session, 500, 490)
        try await click(session, 125, 78)
    }

    private static func click(_ session: Session, _ left: CGFloat, _ top: CGFloat) async throws {
        let frame = try await session.capturePixels()
        try await session.click(local: CGPoint(x: left, y: top), on: frame)
        try await Task.sleep(nanoseconds: 850_000_000)
    }

    private static func typeLine(_ session: Session, _ line: String) async throws {
        try await session.type(line)
        try await session.shortcut(key: 36, modifiers: [])
        try await Task.sleep(nanoseconds: 900_000_000)
    }

    private static func check(_ session: Session, _ id: String, _ text: String) async throws {
        try await Task.sleep(nanoseconds: 650_000_000)
        let frame = try await session.visualCheck([VisualCriterion(id: id, text: text)])
        try session.save(frame, "\(id).png")
    }
}
