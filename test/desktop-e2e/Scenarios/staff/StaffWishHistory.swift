import E2EKit
import Fixtures
import Foundation

@MainActor
public enum StaffWishHistory {
    public nonisolated static let name = "staff-wish-history"

    public static func run(_ session: Session) async throws {
        guard let data = session.dataRoot else { throw E2EError.env("缺少隔离目录") }
        let home = data.appendingPathComponent("home")
        let project = data.appendingPathComponent("history-project")
        let brain = home.appendingPathComponent(".norma/brain")
        let original = ProcessInfo.processInfo.environment["NORMA_BRAIN_DIR"]
        defer {
            session.stop()
            if let original { setenv("NORMA_BRAIN_DIR", original, 1) } else { unsetenv("NORMA_BRAIN_DIR") }
        }
        try FileManager.default.createDirectory(at: brain, withIntermediateDirectories: true)
        setenv("NORMA_BRAIN_DIR", brain.path, 1)
        try session.launch(language: "en", homeDirectory: home)
        _ = try await session.capturePixels()
        session.stop()
        let db = try session.databaseURL()
        try Catalog.seedWorkspace(database: db, name: "History QA")
        try Catalog.suppressFeatureGuide(database: db)
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        try ContentFixture.git(project, ["init", "-q"])
        try Catalog.seedArea(database: db, workspaceName: "History QA", root: project, displayName: "Atlas")
        guard let area = try session.catalog().areas.first else { throw E2EError.env("缺少隔离项目") }

        func enter(_ language: String, theme: String) async throws {
            try VoiceConfigurationFixture.theme(database: db, id: theme)
            try session.launch(language: language, homeDirectory: home)
            try await session.resize(width: 1250, height: 760)
            try await session.visualClick("进入 History QA 工作空间")
            try await session.visualClick("点击 Atlas 项目进入画布")
            try await session.visualClick("点击底栏最左侧的圆形幕僚头像")
        }
        func check(_ label: String, _ criterion: String) async throws {
            try session.save(try await session.visualCheck([VisualCriterion(id: label, text: criterion)]), "\(label).png")
        }
        let trigger = "点击愿望清单标题旁的历史归档图标"
        try await session.step("英文空归档、提示与关闭") {
            try await enter("en", theme: "sapphire-night")
            try await check("01-default", "Goals & wishes 旁有历史图标，创建控件和输入框完整，清单底部没有历史栏。")
            session.videoCaption("悬停查看只读提示，打开空归档")
            let target = try await session.visualLocate("定位 Goals & wishes 旁的历史归档图标")
            try await session.hover(local: target.point, on: target.frame)
            try await check("02-tooltip", "历史图标悬停有反馈，英文提示说明归档只读。")
            try await session.visualClick(trigger)
            try await check("03-empty", "英文只读归档浮层有关闭按钮和空态提示，不含编辑、恢复或删除操作。")
            try await session.visualClick("关闭归档浮层右上角的叉号")
            try await check("04-closed", "浮层已关闭，Goals & wishes 栏位置与默认一致。")
            session.stop()
            return "英文空态和关闭操作已检查"
        }

        let (file, before) = try StaffWishHistoryFixture.install(brain: brain, area: area)
        try await session.step("中文历史列表展开、折行、收起与滚动") {
            try await enter("zh-Hans", theme: "ink-black")
            try await check("05-default", "目标与愿望标题、历史图标和归属筛选同排且互不遮挡，底部没有历史栏。")
            try await session.visualClick(trigger)
            try await check("06-list", "独立只读归档显示 Atlas、会话标题和关闭按钮，消息默认收起。")
            session.videoCaption("展开长标题，浏览前四条消息后收起")
            try await session.visualClick("点击第一条归档核对会话标题")
            try await check("07-preview", "第一条长标题与消息折行，角色可见，预览至第四条，第五条未显示，底层清单位置稳定。")
            try await session.visualClick("再次点击第一条归档核对标题")
            try await check("08-folded", "第一条消息收起，列表恢复原布局。")
            session.videoCaption("滚动到最后一条记录，按 Esc 返回清单")
            let list = try await session.visualLocate("定位历史列表中部的一条会话")
            try await session.scroll(local: list.point, pixels: -1500, on: list.frame)
            try await check("09-scroll", "已滚动至历史记录 16，浮层标题及关闭按钮仍可见。")
            try await session.shortcut(key: 53, modifiers: [])
            try await check("10-escape", "Escape 关闭历史，保留幕僚与愿望清单。")
            return "只读浏览已检查"
        }
        try await session.step("窄栏与分层 Escape") {
            try await session.resize(width: 750, height: 700)
            try await session.visualClick("点击右上角三横线展开愿望清单")
            try await check("11-narrow", "窄栏中标题和历史按钮清晰，归属和项目选择器不重叠。")
            try await session.visualClick(trigger)
            try await check("12-narrow-open", "历史浮层越过窄栏独立展示，列表和关闭按钮均在窗口内。")
            session.videoCaption("Esc 关闭归档，回车重开，点击外部返回")
            try await session.shortcut(key: 53, modifiers: [])
            try await check("13-narrow-closed", "仅归档浮层消失，愿望清单仍展开，控件位置不变。")
            try await session.shortcut(key: 36, modifiers: [])
            try await check("14-keyboard", "回车从历史按钮重开同一只读浮层。")
            try await session.visualClick("点击归档浮层右侧的会话区空白处")
            try await check("15-outside", "点击外部关闭历史，保留愿望清单。")
            guard try Data(contentsOf: file) == before else { throw E2EError.product("历史备份被改写") }
            return "历史备份逐字节未变"
        }
    }
}
