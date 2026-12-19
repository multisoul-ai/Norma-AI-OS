import E2EKit
import Fixtures
import Foundation

/// 验收幕僚 V2 重构：工作空间单会话 + 愿望清单 + 知识地图（建图/拨开迷雾/放大横图）+ 决策记录 + 全局雷达 + 窄窗抽屉。
@MainActor
public enum StaffKnowledgeMap {
    public nonisolated static let name = "staff-knowledge-map"
    public nonisolated static let englishName = "staff-knowledge-map-en"

    public static func run(_ session: Session, english: Bool = false) async throws {
        let root = try StaffKnowledgeMapFixture.install()
        var project: URL?
        let keys = ["ZDOTDIR", "NORMA_BRAIN_DIR", "CLAUDE_CONFIG_DIR"]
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
        setenv("CLAUDE_CONFIG_DIR", root.appendingPathComponent("claude-config").path, 1)
        let language = english ? "en" : "zh-Hans"
        try session.launch(language: language)
        _ = try await session.capturePixels()
        let database = try session.databaseURL()
        guard let dataRoot = session.dataRoot else { throw E2EError.env("缺少隔离数据根目录") }
        session.stop()
        try Catalog.seedWorkspace(database: database, name: "Knowledge Map WS")
        try Catalog.suppressFeatureGuide(database: database)
        try VoiceConfigurationFixture.theme(database: database, id: english ? "sapphire-night" : "ink-black")
        project = try CanvasProjectFixture.install(dataRoot: dataRoot, workspaceName: "Knowledge Map WS")
        try session.launch(language: language)
        try await session.resize(width: 1360, height: 840)

        let wishesTitle = english ? "Wishes" : "愿望清单"
        let chartBtn = english ? "Chart Map" : "一键拆解"
        let expandFogBtn = english ? "Expand Fog" : "拨开迷雾"
        let expandMapBtn = english ? "Expand" : "放大全图"
        let decisionsTab = english ? "Decisions" : "决策记录"
        let radarTab = english ? "Radar" : "全局雷达"

        try await session.step("进入工作空间常驻幕僚单会话，检查顶部脉冲条与三栏骨架") {
            try await session.visualClick("点击 Knowledge Map WS 工作空间卡片进入")
            try await session.visualClick("点击 E2E Project 项目进入画布")
            try await session.visualClick("点击底栏最左侧的浅紫发圆形头像进入幕僚模式")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "three-pane", text: "整体为三栏布局：左侧为无外框壳底的 \(wishesTitle) 栏及输入框，中间圆角卡片顶部内嵌项目脉冲条（含 E2E Project）且下方为单一长会话对话区（空态带 Norma 圆形头像），右侧为知识地图/决策记录/全局雷达三标签圆角面板。无文字重叠或裁切。"),
                VisualCriterion(id: "theme-surface", text: english ? "整体采用深蓝宝石暗色主题（Sapphire Night），三栏底色层次清晰，按钮与图标清晰可辨，输入框左下角附件按钮为中性色调。" : "整体采用墨黑暗色主题（Ink Black），三栏底色层次清晰，按钮与图标清晰可辨，输入框左下角附件按钮为中性色调。")
            ]), "01-three-pane-empty.png")
            return "工作空间单会话三栏骨架与主题正常"
        }

        try await session.step("新建愿望并一键拆解，真机渲染知识地图与中栏更新胶囊") {
            try await session.visualClick("点击左侧 \(wishesTitle) 栏顶部的愿望输入框")
            try await session.type(english ? "Ship Knowledge Map V2" : "完成知识地图 V2 重构")
            try await session.shortcut(key: 36, modifiers: [])
            try await session.visualClick("点击右侧知识地图空白区的 \(chartBtn) 按钮")
            let deadline = Date().addingTimeInterval(35)
            var created = false
            while Date() < deadline {
                if let url = StaffKnowledgeMapFixture.workspaceMapFiles(root).first,
                   let obj = StaffKnowledgeMapFixture.readJSON(url),
                   let nodes = obj["nodes"] as? [[String: Any]],
                   nodes.count >= 5 {
                    created = true
                    break
                }
                try await Task.sleep(nanoseconds: 250_000_000)
            }
            guard created else {
                throw E2EError.product("点击一键拆解后未在 35s 内生成真实知识地图文件")
            }
            try await Task.sleep(nanoseconds: 600_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "dag-rendered", text: "右侧知识地图中清晰展示自上而下收敛指向底部终点（★）的多节点流程图，包含调研/决策/迷雾/执行/终点等不透明圆角卡片、语义边框与状态圆点/分类徽章、带箭头的贝塞尔连线，无节点重叠或裁切，且头部统计行全部胶囊完整显示不被右边缘裁切。"),
                VisualCriterion(id: "map-capsule", text: "中间单会话聊天流中可见用户拆解消息、带 Norma 头像的幕僚文字回复，以及可点击的知识地图更新摘要胶囊（map create · rev 1）。")
            ]), "02-map-created.png")
            return "提示词驱动建图与中栏胶囊闭环通过"
        }

        try await session.step("选中迷雾节点并拨开迷雾，验证后端原子展开与进度刷新") {
            try await session.visualClick("点击右侧知识地图中的迷雾节点卡片（带有斜纹背景和「迷雾」/「Fog」标签）")
            try await session.visualClick("点击底部节点详情区中的 \(expandFogBtn) 按钮")
            let deadline = Date().addingTimeInterval(35)
            var expanded = false
            while Date() < deadline {
                if let url = StaffKnowledgeMapFixture.workspaceMapFiles(root).first,
                   let obj = StaffKnowledgeMapFixture.readJSON(url),
                   let rev = obj["revision"] as? Int,
                   rev >= 2 {
                    expanded = true
                    break
                }
                try await Task.sleep(nanoseconds: 250_000_000)
            }
            guard expanded else {
                throw E2EError.product("点击拨开迷雾后知识地图 revision 未推进到 >=2")
            }
            try await Task.sleep(nanoseconds: 600_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "fog-expanded", text: "右侧知识地图版本号已更新（rev 2），原迷雾节点展开为新增子步骤节点，连线重新收敛指向终点，节点间无遮挡。")
            ]), "03-fog-expanded.png")
            return "迷雾展开与 rev 递增实时渲染通过"
        }

        try await session.step("打开全屏放大横图、切换决策与雷达标签，并验证窄窗浮层抽屉") {
            try await session.visualClick("点击右侧面板顶部分段标签栏最右侧的 \(expandMapBtn) 按钮")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "expanded-horizontal", text: "全屏覆盖层以从左向右的横向拓扑流渲染知识地图并默认适应窗口完整显示至最右侧 ★ 终点锚卡（无断词或裁切），顶部有适应窗口/1:1复原、决策抽屉与关闭按钮，底部展示终点摘要或选中节点详情条。")
            ]), "04-expanded-horizontal.png")
            try await session.shortcut(key: 53, modifiers: []) // Escape
            try await session.visualClick("点击右侧面板顶部的 \(decisionsTab) 标签")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "decisions-tab", text: "右侧切换为 \(decisionsTab) 视图，包含筛选胶囊与永久决策记录卡片（如首次建图/迷雾展开里程碑），排版整洁无重叠。")
            ]), "05-decisions-tab.png")
            try await session.visualClick("点击右侧面板顶部的 \(radarTab) 标签")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "radar-tab", text: "右侧切换为 \(radarTab) 视图，展示 4 格 KPI 卡片（推进中愿望、在跑 Worker、待我拍板、决策记录）及活跃 Worker 墙区域。")
            ]), "06-radar-tab.png")
            try await session.resize(width: 980, height: 760)
            try await session.visualClick("点击中栏顶部项目脉冲条最右侧的面板切换图标按钮，以窄窗浮层抽屉打开幕僚右栏")
            try session.save(try await session.visualCheck([
                VisualCriterion(id: "narrow-overlay", text: "980px 窄窗下幕僚右栏以浮层抽屉形式覆盖在右侧（带半透明暗色遮罩与关闭按钮），中间聊天区未被挤压变形。")
            ]), "07-narrow-overlay.png")
            return "全屏横图、决策记录、全局雷达与窄窗抽屉全部通过"
        }
    }
}
