import E2EKit
import Fixtures
import Foundation

/// 录帧器：通过 App 内部控制通道捕获高清 Metal 帧，并使用 ffmpeg 合成流畅 24fps H.264 MP4。
@MainActor
final class ShowcaseRecorder {
    private let dir: URL
    private var entries: [(file: String, duration: Double)] = []
    private var seq = 0

    init() throws {
        dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("norma-showcase-frames-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    func snap(_ session: Session, hold: Double = 1.6, saveAs name: String? = nil) async throws {
        let frame = try await session.capturePixels()
        if let name {
            try session.save(frame, name)
        }
        seq += 1
        let fname = String(format: "frame_%05d.png", seq)
        try frame.pngData.write(to: dir.appendingPathComponent(fname))
        entries.append((fname, max(hold, 0.08)))
    }

    func recordBurst(_ session: Session, frames: Int, intervalMs: UInt64 = 160) async throws {
        let dur = Double(intervalMs) / 1000.0
        for _ in 0..<frames {
            try await snap(session, hold: dur)
            try await Task.sleep(nanoseconds: intervalMs * 1_000_000)
        }
    }

    func recordWhile(
        _ session: Session,
        timeout: TimeInterval,
        pollMs: UInt64 = 180,
        until done: () -> Bool
    ) async throws -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        let dur = Double(pollMs) / 1000.0
        while Date() < deadline {
            try await snap(session, hold: dur)
            if done() {
                try await recordBurst(session, frames: 4, intervalMs: 180)
                return true
            }
            try await Task.sleep(nanoseconds: pollMs * 1_000_000)
        }
        return done()
    }

    func exportMP4(to outputURL: URL) throws {
        guard !entries.isEmpty else { throw E2EError.driver("录屏帧序列为空") }
        try FileManager.default.createDirectory(
            at: outputURL.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        var manifest = ""
        for entry in entries {
            let path = dir.appendingPathComponent(entry.file).path
            manifest += "file '\(path)'\n"
            manifest += String(format: "duration %.3f\n", entry.duration)
        }
        if let last = entries.last {
            manifest += "file '\(dir.appendingPathComponent(last.file).path)'\n"
        }
        let listURL = dir.appendingPathComponent("frames.txt")
        try Data(manifest.utf8).write(to: listURL)

        let ffmpeg = "/opt/homebrew/bin/ffmpeg"
        guard FileManager.default.isExecutableFile(atPath: ffmpeg) else {
            throw E2EError.env("未找到 ffmpeg：\(ffmpeg)")
        }
        let logURL = dir.appendingPathComponent("ffmpeg.log")
        FileManager.default.createFile(atPath: logURL.path, contents: nil)
        let logHandle = try FileHandle(forWritingTo: logURL)
        defer { try? logHandle.close() }
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: ffmpeg)
        proc.arguments = [
            "-nostdin",
            "-y",
            "-f", "concat",
            "-safe", "0",
            "-i", listURL.path,
            "-vf", "scale=1920:1160:force_original_aspect_ratio=decrease,pad=1920:1160:(ow-iw)/2:(oh-ih)/2:color=0x111318,fps=24",
            "-c:v", "libx264",
            "-preset", "medium",
            "-crf", "18",
            "-pix_fmt", "yuv420p",
            "-movflags", "+faststart",
            outputURL.path,
        ]
        proc.standardInput = FileHandle.nullDevice
        proc.standardOutput = FileHandle.nullDevice
        proc.standardError = logHandle
        try proc.run()
        proc.waitUntilExit()
        if proc.terminationStatus != 0 {
            let err = (try? String(contentsOf: logURL, encoding: .utf8)) ?? ""
            throw E2EError.env("ffmpeg 导出 MP4 失败（code \(proc.terminationStatus)）：\(err.suffix(400))")
        }
        try? FileManager.default.removeItem(at: dir)
    }
}

/// 幕僚 V2 全场景 Mock 验收与高清 MP4 录屏演示：覆盖全部对话场景、Norma 头像、流式思考、
/// 多项目脉冲条透镜、知识地图全状态/跨层绕行/关键路径/迷雾展开/全屏横图、决策记录、全局雷达与窄窗抽屉。
@MainActor
public enum StaffKnowledgeMapShowcase {
    public nonisolated static let name = "staff-knowledge-map-showcase"

    public static func run(_ session: Session) async throws {
        let root = try StaffKnowledgeMapFixture.install()
        var projectDirs: [URL] = []
        let keys = ["ZDOTDIR", "NORMA_BRAIN_DIR", "CLAUDE_CONFIG_DIR"]
        let previous = Dictionary(uniqueKeysWithValues: keys.map { ($0, ProcessInfo.processInfo.environment[$0]) })
        defer {
            session.stop()
            for key in keys {
                if let value = previous[key] ?? nil { setenv(key, value, 1) } else { unsetenv(key) }
            }
            for path in [root] + projectDirs {
                try? FileManager.default.removeItem(at: path)
            }
        }
        setenv("ZDOTDIR", root.path, 1)
        setenv("NORMA_BRAIN_DIR", root.path, 1)
        setenv("CLAUDE_CONFIG_DIR", root.appendingPathComponent("claude-config").path, 1)

        try session.launch(language: "zh-Hans")
        _ = try await session.capturePixels()
        let database = try session.databaseURL()
        session.stop()

        try Catalog.seedWorkspace(database: database, name: "Norma 全场景工作空间")
        try Catalog.suppressFeatureGuide(database: database)
        try VoiceConfigurationFixture.theme(database: database, id: "ink-black")
        projectDirs = try StaffKnowledgeMapShowcaseData.installProjects(
            database: database,
            workspaceName: "Norma 全场景工作空间"
        )
        let catalog = try session.catalog()
        guard let ws = catalog.workspaces.first(where: { $0.name == "Norma 全场景工作空间" }) else {
            throw E2EError.env("未找到预置的 showcase 工作空间")
        }
        let wsAreas = catalog.areas.filter { $0.workspaceId == ws.id }
        try StaffKnowledgeMapShowcaseData.seedWorkspaceState(
            brainRoot: root,
            workspaceID: ws.id,
            areas: wsAreas
        )

        try session.launch(language: "zh-Hans")
        try await session.resize(width: 1440, height: 870)
        let recorder = try ShowcaseRecorder()

        try await session.step("第 1 幕：进入工作空间幕僚，验收完整三栏高保真布局与 Norma 头像") {
            try await session.visualClick("点击 Norma 全场景工作空间 卡片进入")
            try await session.visualClick("点击 Norma-AI-OS 项目卡片进入画布")
            try await session.visualClick("点击底栏最左侧的浅紫发圆形头像进入幕僚模式")
            try await Task.sleep(nanoseconds: 700_000_000)
            try await recorder.snap(session, hold: 2.2, saveAs: "01-showcase-overview.png")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "norma-avatar", text: "中栏对话流中 Norma 的回复顶部显示清晰的 36px 圆形 Norma 头像（紫青渐变环与在线绿点）、Norma 与 Super-Agent 徽标及时间戳，下方可见可折叠的思考/工具步骤摘要条、Markdown 正文、推进图更新胶囊与带宠物头像的 Worker 卡片；右对齐的用户消息气泡完整换行、绝不超出中栏右边界或裁切文字。"),
                VisualCriterion(id: "wayfinder-full", text: "右栏推进图顶部为 5 行 Hero（含 20px 大号剩余计数、6 段堆叠进度条、直达路径开关），点阵画布中展示多状态圆角节点（已完成/待拍板/执行中/斜纹迷雾/前沿就绪/虚线待定）、跨层绕行曲线与底部渐变 ★ 终点锚卡；左栏为无外框壳底的分组愿望清单。"),
            ]), "01-showcase-verified.png")
            return "三栏高保真布局与 Norma 头像通过"
        }

        try await session.step("第 2 幕：项目脉冲条透镜筛选 + 展开记忆摘要与思考过程") {
            try await session.visualClick("点击中栏顶部嵌入式项目脉冲条中的 norma-ios 胶囊")
            try await recorder.snap(session, hold: 1.8, saveAs: "02-project-lens.png")
            try await session.visualClick("点击中栏顶部项目脉冲条最左侧的 全部 按钮恢复全局视图")
            try await recorder.snap(session, hold: 1.0)
            try await session.visualClick("点击中栏顶部对话区上方的记忆摘要折叠胶囊展开长期记忆")
            try await recorder.snap(session, hold: 1.6, saveAs: "03-memory-expanded.png")
            try await session.visualClick("再次点击中栏顶部的长期记忆摘要胶囊将其收起，恢复宽敞的聊天视野")
            try await recorder.snap(session, hold: 0.7)
            try await session.visualClick("点击中栏底部 Norma 回复中、头像下方 Markdown 正文上方的可折叠思考/工具步骤摘要行以展开详细步骤")
            try await recorder.snap(session, hold: 1.6, saveAs: "04-process-expanded.png")
            return "透镜高亮、记忆摘要与思考过程展开通过"
        }

        try await session.step("第 3 幕：推进图交互（详情栏、依赖芯片跳转、直达路径与全屏横向图）") {
            try await session.visualClick("点击右栏推进图中的暖色「确认离线冲突默认策略」待拍板节点")
            try await recorder.snap(session, hold: 1.8, saveAs: "05-node-detail-hitl.png")
            try await session.visualClick("点击右栏 Hero 区右侧的「直达路径」按钮高亮关键路径")
            try await recorder.snap(session, hold: 1.8, saveAs: "06-critical-path.png")
            try await session.visualClick("再次点击「直达路径」按钮恢复全部节点亮度")
            try await recorder.snap(session, hold: 0.9)
            try await session.visualClick("点击右栏顶部标签栏最右侧的「放大全图」按钮")
            try await recorder.snap(session, hold: 2.0, saveAs: "07-expanded-horizontal.png")
            try await session.visualClick("点击全屏放大图右上角的「决策抽屉」按钮滑出决策记录侧栏")
            try await recorder.snap(session, hold: 1.8, saveAs: "08-expanded-drawer.png")
            try await session.shortcut(key: 53, modifiers: [])
            try await Task.sleep(nanoseconds: 350_000_000)
            try await recorder.snap(session, hold: 0.9)
            return "详情栏、关键路径与全屏横向图交互通过"
        }

        try await session.step("第 4 幕：现场流式一键拆解建图（rev 1）与拨开迷雾（rev 2）直播录制") {
            try await session.visualClick("点击左侧愿望清单中「愿望与待办」组里的「完成推进图 V2 全流程验收」愿望")
            try await recorder.snap(session, hold: 1.6, saveAs: "09-empty-map-card.png")
            let beforeCount = StaffKnowledgeMapFixture.workspaceMapFiles(root).count
            try await session.visualClick("点击右侧推进图空白卡片中央的「一键拆解」主按钮")
            let created = try await recorder.recordWhile(session, timeout: 35, pollMs: 160) {
                StaffKnowledgeMapFixture.workspaceMapFiles(root).count > beforeCount
            }
            guard created else { throw E2EError.product("流式一键拆解未在 35s 内生成新推进图") }
            try await Task.sleep(nanoseconds: 500_000_000)
            try await recorder.snap(session, hold: 2.0, saveAs: "10-live-map-rev1.png")

            try await session.visualClick("点击右侧新生成推进图中带有斜纹背景的「待定：迁移细节」迷雾节点")
            try await recorder.snap(session, hold: 1.4)
            try await session.visualClick("点击右侧底部节点详情栏中的「拨开迷雾」按钮")
            let expanded = try await recorder.recordWhile(session, timeout: 35, pollMs: 160) {
                StaffKnowledgeMapFixture.workspaceMapFiles(root).contains { url in
                    guard url.lastPathComponent != "map-sync.json",
                          let obj = StaffKnowledgeMapFixture.readJSON(url),
                          let rev = obj["revision"] as? Int else { return false }
                    return rev >= 2
                }
            }
            guard expanded else { throw E2EError.product("流式拨开迷雾未在 35s 内推进到 rev 2") }
            try await Task.sleep(nanoseconds: 500_000_000)
            try await recorder.snap(session, hold: 2.0, saveAs: "11-live-fog-rev2.png")
            return "现场流式建图 rev 1 与拨开迷雾 rev 2 直播通过"
        }

        try await session.step("第 5 幕：自由对话流式回复演示") {
            try await session.visualClick("点击中栏底部的圆角多行对话输入框")
            try await session.type("汇总当前三个项目的阻塞风险并给出下一步建议")
            try await recorder.snap(session, hold: 0.9)
            let beforePrompts = (try? String(contentsOf: root.appendingPathComponent("prompts.jsonl")))?.split(separator: "\n").count ?? 0
            try await session.shortcut(key: 36, modifiers: [])
            _ = try await recorder.recordWhile(session, timeout: 20, pollMs: 160) {
                let nowPrompts = (try? String(contentsOf: root.appendingPathComponent("prompts.jsonl")))?.split(separator: "\n").count ?? 0
                return nowPrompts > beforePrompts
            }
            try await recorder.recordBurst(session, frames: 8, intervalMs: 180)
            try await recorder.snap(session, hold: 2.0, saveAs: "12-live-free-chat.png")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "free-chat-summary", text: "中栏底部最新一条 Norma 回复内容为当前三个项目（norma-ios、Norma-AI-OS、agent-demo）的阻塞风险与下一步推进建议，而不是上一轮的迷雾展开文案。"),
            ]), "12-live-free-chat-verified.png")
            return "自由对话流式思考与三项目风险汇总回复通过"
        }

        try await session.step("第 6 幕：决策记录深度交互、全局雷达 Bloub 宠物墙、历史归档与窄窗抽屉") {
            try await session.visualClick("点击左侧愿望清单顶部「推进中的目标」组里的「上线跨项目多端同步架构」切回主目标")
            try await recorder.snap(session, hold: 1.0)
            try await session.visualClick("点击右侧面板顶部分段栏中的「决策记录」标签")
            try await recorder.snap(session, hold: 1.8, saveAs: "13-decisions-ledger.png")
            try await session.visualClick("点击决策记录列表中某条自动决策卡片上的「为什么」折叠按钮展开原因")
            try await recorder.snap(session, hold: 1.4)
            try await session.visualClick("点击决策记录卡片上的「以后这类先问我」策略开关按钮")
            try await recorder.snap(session, hold: 1.6, saveAs: "14-decisions-policy-toggled.png")
            try await session.visualClick("点击右侧面板顶部分段栏中的「全局雷达」标签")
            try await recorder.snap(session, hold: 2.2, saveAs: "15-radar-bloub-wall.png")
            try await session.visualClick("点击愿望清单标题旁的历史图标打开只读归档浮层")
            try await recorder.snap(session, hold: 1.2)
            try await session.visualClick("点击历史归档浮层中的第一条旧版任务标题展开只读对话内容")
            try await recorder.snap(session, hold: 1.8, saveAs: "16-legacy-archive.png")
            try await session.shortcut(key: 53, modifiers: [])
            try await session.resize(width: 980, height: 760)
            try await Task.sleep(nanoseconds: 350_000_000)
            try await recorder.snap(session, hold: 1.2)
            try await session.visualClick("点击中栏顶部脉冲条最右侧的面板切换图标以浮层抽屉打开右栏")
            try await recorder.snap(session, hold: 2.2, saveAs: "17-narrow-drawer.png")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "narrow-final", text: "980px 窄窗下右栏以带半透明遮罩的圆角浮层抽屉覆盖右侧，展示全局雷达（含 58px 环形进度、KPI 与 Bloub 宠物 Worker 墙），中栏 Norma 头像对话流保持可读无变形。"),
            ]), "17-narrow-verified.png")
            return "决策、雷达、归档与窄窗抽屉全流程通过"
        }

        let defaultOut = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
            .appendingPathComponent("artifacts/staff-knowledge-map-acceptance/staff-v2-showcase.mp4")
        let mp4Path = ProcessInfo.processInfo.environment["NORMA_SHOWCASE_MP4"]
            .map { URL(fileURLWithPath: $0) } ?? defaultOut
        try recorder.exportMP4(to: mp4Path)
        if let runOutput = session.output {
            let copyURL = runOutput.appendingPathComponent("staff-v2-showcase.mp4")
            try? FileManager.default.removeItem(at: copyURL)
            try? FileManager.default.copyItem(at: mp4Path, to: copyURL)
        }
        print("已导出全场景录屏 MP4：\(mp4Path.path)")
    }
}
