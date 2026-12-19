import E2EKit
import Fixtures
import Foundation

@MainActor
public enum CanvasSplitShortcuts {
    public nonisolated static let name = "canvas-split-shortcuts"

    public static func run(_ session: Session) async throws {
        guard session.visualReview else { throw E2EError.env("canvas-split-shortcuts 需要 --visual") }
        let workspace = "SplitShortcutCheck"
        var project: URL?
        var fakeShell: FakeStartupAgentShell.Install?
        defer {
            session.stop()
            if let project { try? FileManager.default.removeItem(at: project) }
            if let fakeShell { try? FileManager.default.removeItem(at: fakeShell.root) }
        }

        try await session.step("准备隔离工作空间与假 Agent CLI 环境") {
            let shell = try FakeStartupAgentShell.install()
            try shell.releaseCodex()
            let codexBin = shell.root.appendingPathComponent("bin/codex")
            let fastCodex = """
            #!/bin/sh
            if [ "$1" = "--version" ]; then echo "codex-cli 0.1.0"; exit 0; fi
            echo "\(FakeStartupAgentShell.codexBanner)"
            /usr/bin/python3 "$NORMA_FAKE_ROOT/bin/send-session-start" Codex
            exec sleep 3600
            """
            try Data((fastCodex + "\n").utf8).write(to: codexBin)
            try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: codexBin.path)
            fakeShell = shell
            setenv("ZDOTDIR", shell.root.path, 1)
            try session.launch(language: "zh-Hans", homeDirectory: shell.home)
            let database = try session.databaseURL()
            _ = try await session.waitCatalog(timeout: 20) { _ in FileManager.default.fileExists(atPath: database.path) }
            session.stop()
            guard let data = session.dataRoot else { throw E2EError.env("缺少数据目录") }
            try Catalog.seedWorkspace(database: database, name: workspace)
            try Catalog.suppressFeatureGuide(database: database)
            try VoiceConfigurationFixture.theme(database: database, id: "ink-black")
            project = try CanvasProjectFixture.install(dataRoot: data, workspaceName: workspace)
            try await open(session, language: "zh-Hans", home: shell.home)
            return "已进入中文墨黑项目画布"
        }

        try await session.step("⌘1 创建首张终端，⌘R 弹出右侧分屏预览并原地切换 ⌘⇧R 与 Esc 取消") {
            try await session.shortcut(key: 18, modifiers: [0x37]) // ⌘1: Terminal
            try await Task.sleep(nanoseconds: 900_000_000)
            try await session.shortcut(key: 15, modifiers: [0x37]) // ⌘R: Split Right
            try await check(session, "picker-right", "画布右半区出现主题强调色半透明分屏预览槽和紧凑选卡浮层，标题为向右分屏，方向按钮显示向右分屏 ⌘R 与向下分屏 ⌘⇧R，列表包含终端、Claude、Codex 及 1·⌘1 / 2·⌘2 / 3·⌘3 快捷键提示，行高整齐无裁切露头和文字重叠")
            try await session.shortcut(key: 15, modifiers: [0x37, 0x38]) // ⌘⇧R: Split Down
            try await check(session, "picker-down", "预览槽与选卡浮层原地切换至画布下半区，标题切为向下分屏，未新建多余卡片")
            try await session.shortcut(key: 53, modifiers: []) // Esc 取消
            try await Task.sleep(nanoseconds: 400_000_000)
            return "预览切换与取消正常"
        }

        try await session.step("⌘R → ⌘2 向右分屏创建 Claude，⌘⇧R → 3 向下分屏创建 Codex") {
            try await session.shortcut(key: 15, modifiers: [0x37]) // ⌘R
            try await Task.sleep(nanoseconds: 350_000_000)
            try await session.shortcut(key: 19, modifiers: [0x37]) // ⌘2: Claude
            try await Task.sleep(nanoseconds: 1_800_000_000)
            try await check(session, "right-claude", "左右等宽两张卡片：左侧为终端，右侧为 Claude 卡片且显示 CLAUDE BANNER，选卡浮层已关闭")

            try await session.shortcut(key: 15, modifiers: [0x37, 0x38]) // ⌘⇧R
            try await Task.sleep(nanoseconds: 350_000_000)
            try await session.shortcut(key: 20, modifiers: []) // 裸数字 3: Codex
            try await Task.sleep(nanoseconds: 1_800_000_000)
            try await check(session, "nested-codex", "左一右二嵌套布局：左侧通栏终端、右上 Claude 显示 CLAUDE BANNER、右下 Codex 显示 CODEX BANNER，卡片不重叠")
            return "嵌套分屏创建 Claude 与 Codex"
        }

        try await session.step("验证常规 ⌘1 兼容原有顶层网格新建，并检查英文蓝宝石之夜选卡浮层") {
            try await session.shortcut(key: 18, modifiers: [0x37]) // 常规 ⌘1: Terminal
            try await Task.sleep(nanoseconds: 1_000_000_000)
            try await check(session, "cmd1-compat", "原有左一右二分屏子树保留在左侧区域，右侧新增一张独立顶层终端卡片，共四张卡片清晰排布不重叠")

            session.stop()
            try VoiceConfigurationFixture.theme(database: session.databaseURL(), id: "sapphire-night")
            guard let shell = fakeShell else { throw E2EError.env("缺少假 CLI 环境") }
            try await open(session, language: "en", home: shell.home)
            try await click(session, 1060, 260) // 重启后画布有 4 张未选中卡片，先单击选中右侧终端再分屏
            try await session.shortcut(key: 15, modifiers: [0x37]) // ⌘R
            try await check(session, "picker-en", "英文蓝宝石之夜主题下弹出 Split right 选卡浮层与分屏预览槽，方向按钮显示 Split right ⌘R 与 Split down ⌘⇧R，列表文字和快捷键提示完整清晰无重叠")
            try await session.shortcut(key: 53, modifiers: [])
            return "⌘1 兼容与英文双主题验收完成"
        }
    }

    private static func open(_ session: Session, language: String, home: URL) async throws {
        try session.launch(language: language, homeDirectory: home)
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

    private static func check(_ session: Session, _ id: String, _ text: String) async throws {
        try await Task.sleep(nanoseconds: 650_000_000)
        let frame = try await session.visualCheck([VisualCriterion(id: id, text: text)])
        try session.save(frame, "\(id).png")
    }
}
