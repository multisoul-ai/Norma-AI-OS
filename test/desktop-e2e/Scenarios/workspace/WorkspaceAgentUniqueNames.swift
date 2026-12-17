import E2EKit
import Fixtures
import Foundation

/// 同一工作空间的两个项目各有独立定义库：新建卡片不得撞名，旧重名在加载时只改较新的一方。
@MainActor
public enum WorkspaceAgentUniqueNames {
    public nonisolated static let name = "workspace-agent-unique-names"
    private static let workspace = "Unique Names"

    public static func run(_ session: Session) async throws {
        let shell = try FakeAgentShell.install()
        let projects = URL(fileURLWithPath: "/private/tmp", isDirectory: true)
            .appendingPathComponent("norma-unique-names-\(UUID().uuidString)", isDirectory: true)
        let previousZdotdir = ProcessInfo.processInfo.environment["ZDOTDIR"]
        defer {
            session.stop()
            if let previousZdotdir { setenv("ZDOTDIR", previousZdotdir, 1) } else { unsetenv("ZDOTDIR") }
            try? FileManager.default.removeItem(at: shell)
            try? FileManager.default.removeItem(at: projects)
        }
        setenv("ZDOTDIR", shell.path, 1)

        try await session.step("Alpha、Beta 同属一个工作空间，各新建一张 Codex 卡") {
            try session.launch(language: "zh-Hans")
            _ = try await session.wait(Expectation(anyOf: ["新建工作空间", "创建工作空间"], timeout: 25))
            let database = try session.databaseURL()
            session.stop()
            try Catalog.seedWorkspace(database: database, name: workspace)
            try Catalog.suppressFeatureGuide(database: database)
            for project in ["Alpha", "Beta"] {
                let root = projects.appendingPathComponent(project, isDirectory: true)
                try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
                try Data("\(project)\n".utf8).write(to: root.appendingPathComponent("README.md"))
                try Catalog.seedArea(database: database, workspaceName: workspace, root: root, displayName: project)
            }
            try session.launch(language: "zh-Hans")
            try await session.resize(width: 1280, height: 800)
            try await openWorkspace(session)
            try await enter(session, "Alpha")
            try await newCodexCard(session)
            try await waitFor("Alpha 定义") { try names(session).flatMap { $0 } == ["Alan"] }
            try await switchProject(session, from: "Alpha", to: "Beta")
            try await newCodexCard(session)
            try await waitFor("Beta 定义") { try names(session).count == 2 }
            let all = try names(session)
            guard all.flatMap({ $0 }).sorted() == ["Alan", "Bella"] else {
                throw E2EError.product("同空间两个项目的卡片名应分别为 Alan、Bella，实际 \(all)")
            }
            try session.save(try await cardTitle(session, shows: "Bella", not: "Alan"), "01-beta-new-card.png")
            // 切走项目时落盘 Beta 画布；驱动随后直接结束进程，不经过退出保存。
            try await switchProject(session, from: "Beta", to: "Alpha")
            return "Alpha=Alan，Beta=Bella"
        }

        try await session.step("预置旧重名：Beta 的定义与卡片标题都改成 Alan 且更晚创建") {
            session.stop()
            let data = try dataRoot(session)
            guard let beta = try definitionDatabases(data).first(where: { try name(in: $0) == "Bella" }) else {
                throw E2EError.product("找不到 Beta 的定义库")
            }
            try SQLRaw.execute(database: beta, statements: [(
                sql: "UPDATE agent_definitions SET name='Alan', name_key='alan', speech_alias='艾伦', created_at_unix=created_at_unix+100",
                bindings: []
            )])
            let canvases = try FileManager.default.contentsOfDirectory(
                at: data.appendingPathComponent("desktop-canvases"), includingPropertiesForKeys: nil
            ).filter { $0.pathExtension == "sqlite" }
            let bella = try canvases.filter {
                (try SQLRaw.scalar(database: $0, "SELECT count(*) FROM canvas_snapshots WHERE json LIKE '%\"alias\":\"Bella\"%'") ?? 0) > 0
            }
            guard bella.count == 1 else {
                throw E2EError.product("应有且仅有 Beta 画布保存了 Bella 卡片，实际 \(bella.count) 个")
            }
            for canvas in canvases {
                try SQLRaw.execute(database: canvas, statements: [(
                    sql: "UPDATE canvas_snapshots SET json=replace(json, '\"alias\":\"Bella\"', '\"alias\":\"Alan\"')",
                    bindings: []
                )])
            }
            let seeded = try names(session)
            guard seeded.flatMap({ $0 }) == ["Alan", "Alan"] else {
                throw E2EError.product("应已构造两个 Alan，实际 \(seeded)")
            }
            return "两库均为 Alan，Beta 较新"
        }

        try await session.step("重启并打开 Beta：较新的 Beta 改名，Alpha 保留 Alan") {
            try session.launch(language: "zh-Hans")
            try await session.resize(width: 1280, height: 800)
            try await openWorkspace(session)
            try await enter(session, "Beta")
            let repaired = try names(session).flatMap { $0 }.sorted()
            guard repaired == ["Alan", "Bella"] else {
                throw E2EError.product("加载后应只把一方改名为 Bella，实际 \(repaired)")
            }
            try session.save(try await cardTitle(session, shows: "Bella", not: "Alan"), "02-beta-repaired.png")
            try await switchProject(session, from: "Beta", to: "Alpha")
            try session.save(try await cardTitle(session, shows: "Alan", not: "Bella"), "03-alpha-kept.png")
            return "Beta→Bella，Alpha 保持 Alan"
        }
    }

    private static func openWorkspace(_ session: Session) async throws {
        try session.save(try await session.wait(Expectation(allOf: [workspace], timeout: 25)), "nav-workspaces.png")
        try await session.act("进入 \(workspace)", expect: Expectation(allOf: ["所有项目"], timeout: 8)) {
            try await session.click(matching: [workspace], pick: .bottom)
        }
    }

    private static func enter(_ session: Session, _ project: String) async throws {
        try await session.act("进入 \(project) 画布", expect: Expectation(allOf: [project], absent: ["所有项目"], timeout: 12)) {
            try await session.click(matching: [project], pick: .bottom)
        }
        try await Task.sleep(nanoseconds: 1_500_000_000)
        try session.save(try await session.capture(), "nav-\(project)-entered.png")
    }

    private static func switchProject(_ session: Session, from _: String, to: String) async throws {
        // Dock 右侧的 01/02 是按添加顺序排列的项目切换按钮（Alpha=01，Beta=02）；字号小、OCR 不稳，
        // 按 1280×800 窗口内实测位置点击：01 在宽 69.9%，02 在宽 72.6%，高 94%。
        try await session.act("切到 \(to)", expect: Expectation(allOf: [to], timeout: 12)) {
            let frame = try await session.capture()
            let x = to == "Alpha" ? 0.699 : 0.726
            try await session.click(
                local: CGPoint(x: Double(frame.windowFrame.width) * x, y: Double(frame.windowFrame.height) * 0.94),
                on: frame
            )
        }
        try await Task.sleep(nanoseconds: 1_500_000_000)
        try session.save(try await session.capture(), "nav-\(to)-switched.png")
    }

    /// 卡片标题由 OCR 读取：当前画布应出现 `shows`，不应出现 `not`。
    private static func cardTitle(_ session: Session, shows: String, not other: String) async throws -> Frame {
        let frame = try await session.wait(Expectation(allOf: [shows], timeout: 12))
        guard !frame.contains(other) else {
            throw E2EError.product("画布上不应出现 \(other)：\(frame.summary)")
        }
        return frame
    }

    private static func newCodexCard(_ session: Session) async throws {
        try await Task.sleep(nanoseconds: 800_000_000)
        try await session.shortcut(key: 20, modifiers: [0x37]) // Cmd+3: Codex.
    }

    private static func dataRoot(_ session: Session) throws -> URL {
        guard let data = session.dataRoot else { throw E2EError.env("缺少隔离数据目录") }
        return data
    }

    private static func definitionDatabases(_ data: URL) throws -> [URL] {
        let directory = data.appendingPathComponent("desktop-project-definitions")
        guard FileManager.default.fileExists(atPath: directory.path) else { return [] }
        return try FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)
            .filter { $0.pathExtension == "sqlite" }
    }

    private static func name(in database: URL) throws -> String? {
        try SQLRaw.text(database: database, "SELECT name FROM agent_definitions ORDER BY id LIMIT 1")
    }

    /// 每个项目定义库的全部名称；没有定义的库不计入。
    private static func names(_ session: Session) throws -> [[String]] {
        try definitionDatabases(try dataRoot(session)).compactMap { database in
            let count = try SQLRaw.scalar(database: database, "SELECT count(*) FROM agent_definitions") ?? 0
            guard count > 0 else { return nil }
            return try (0..<count).compactMap { offset in
                try SQLRaw.text(database: database, "SELECT name FROM agent_definitions ORDER BY id LIMIT 1 OFFSET \(offset)")
            }
        }
    }

    private static func waitFor(_ label: String, _ condition: () throws -> Bool) async throws {
        // 15s = 75 × 200ms，足够隔离环境下创建定义并写库。
        for _ in 0..<75 {
            if try condition() { return }
            try await Task.sleep(nanoseconds: 200_000_000)
        }
        throw E2EError.product("超时：\(label)")
    }
}
