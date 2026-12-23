import CryptoKit
import E2EKit
import Fixtures
import Foundation

/// 验收工作空间幕僚愿望行菜单、删除确认弹窗、删除与恢复、运行中保护、选中态、最后一项空态、
/// 重启持久化、多主题对照、长标题折行与窄栏抽屉（全隔离数据，不触碰用户真实目录）。
@MainActor
public enum StaffWishLifecycle {
    public nonisolated static let name = "staff-wish-lifecycle"

    public nonisolated static let radarName = "staff-wish-radar"

    public static func run(_ session: Session, radar: Bool = false) async throws {
        guard let data = session.dataRoot else { throw E2EError.env("缺少隔离目录") }
        let home = data.appendingPathComponent("home")
        let brainRoot = home.appendingPathComponent(".norma/brain")
        let original = ProcessInfo.processInfo.environment["NORMA_BRAIN_DIR"]
        defer {
            session.stop()
            if let original { setenv("NORMA_BRAIN_DIR", original, 1) } else { unsetenv("NORMA_BRAIN_DIR") }
        }
        try FileManager.default.createDirectory(at: brainRoot, withIntermediateDirectories: true)
        setenv("NORMA_BRAIN_DIR", brainRoot.path, 1)

        try session.launch(language: "zh-Hans", homeDirectory: home)
        _ = try await session.capturePixels()
        let database = try session.databaseURL()
        session.stop()

        let wsName = "Wish Lifecycle WS"
        try Catalog.seedWorkspace(database: database, name: wsName)
        try Catalog.suppressFeatureGuide(database: database)
        try Catalog.seedSetting(database: database, key: "appearance.theme.v1", value: radar ? (ProcessInfo.processInfo.environment["NORMA_E2E_RADAR_THEME"] ?? "ink-black") : "ink-black")
        try installProjects(database: database, workspaceName: wsName, data: data)

        let catalog = try session.catalog()
        guard let ws = catalog.workspaces.first(where: { $0.name == wsName }) else {
            throw E2EError.env("未找到预置测试工作空间 \(wsName)")
        }
        let areas = catalog.areas.filter { $0.workspaceId == ws.id }
        guard areas.count == 2 else { throw E2EError.env("预置项目未就绪") }
        let wsDir = try seedFullWorkspace(brainRoot: brainRoot, workspaceID: ws.id, areas: areas, readyForReview: radar)
        let wishesURL = wsDir.appendingPathComponent("wishes.json")
        let idleMapURL = wsDir.appendingPathComponent("maps/map-idle.json")
        let runningMapURL = wsDir.appendingPathComponent("maps/map-running.json")
        let decisionsURL = wsDir.appendingPathComponent("staff_decisions.jsonl")
        let idle = try Data(contentsOf: idleMapURL)
        let active = try Data(contentsOf: runningMapURL)
        let decisions = try Data(contentsOf: decisionsURL)
        func check(_ label: String, _ text: String) async throws {
            try session.save(try await session.visualCheck([VisualCriterion(id: label, text: text)]), "\(label).png")
        }
        func checkRecords() throws {
            guard try Data(contentsOf: idleMapURL) == idle,
                  try Data(contentsOf: runningMapURL) == active,
                  try Data(contentsOf: decisionsURL) == decisions else {
                throw E2EError.product("推进图或决策账本发生变化")
            }
        }

        try session.launch(language: "zh-Hans", homeDirectory: home)
        try await session.resize(width: 1360, height: 840)

        try await session.step("默认态与长内容折行（1360x840）") {
            try await enterWorkspaceStaff(session, wsName: wsName)
            try await Task.sleep(nanoseconds: 600_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "default-layout-and-wrap",
                    text: "左侧愿望清单中同时存在「推进中的目标」「愿望与待办」和折叠的「▸ 已完成 (1)」，此时还没有「已删除」分组；每条愿望右侧均有清晰可辨的「⋯」菜单按钮；带推进图的长标题 Agent 愿望和长标题个人「我」愿望均自然多行折行，无文字裁切、重叠或被「⋯」按钮遮挡；右侧显示对应推进图。"
                )
            ]), "01-default-dark-wrapping.png")
            return "默认布局、静态菜单入口与长标题折行正常"
        }

        if radar {
            try await session.step("从目标返回总览，展开决策并定位推进图") {
                try await session.visualClick("点击右栏左上角的总览按钮")
                try await check("02-radar", "全局执行雷达中已推进 1 / 4 项，需你 1、运行中 0、待验收 1。首个目标显示紫色待验收圆点。两个目标的进度条、等待确认的 Daisy Worker 卡、决策与自主处理记录在同一滚动栏内。左侧没有选中底色。")
                try await session.visualClick("点击活跃 Workers 区的 Daisy")
                try await check("02b-worker", "左侧核心同步压测目标高亮，右侧定位到运行并发压测节点，并出现待你拍板提示。")
                try await session.visualClick("点击右栏左上角的总览按钮")
                try await session.visualClick("点击右栏决策筛选中的待处理")
                try await check("03-filter", "待处理为零，决策列表显示空态；进度与目标仍然可见。")
                try await session.visualClick("点击右栏决策筛选中的自主")
                try await session.visualClick("点击记录中的为什么展开详情")
                try await check("04-why", "记录已展开，呈现详细信息，定位入口可点击。")
                try await session.visualClick("点击该决策的推进图定位入口")
                try await check("05-map", "右侧返回推进图，左侧同步选中对应的第一个目标。")
                try checkRecords()
                return "全局筛选与决策定位不改写图或账本"
            }
            try await session.step("按归属筛选、切换愿望负责人、展开已完成") {
                try await session.visualClick("点击左栏标题右侧的我筛选")
                try await session.visualClick("点击左栏个人发版愿望的标题")
                try await check("06-personal", "仅保留个人项，长标题折行，右侧详情提供拆解、对话、完成操作。")
                try await session.visualClick("点击左侧个人发版愿望下方的我标签切换归属")
                try await waitUntil("负责人切换写入愿望清单") {
                    try readWishes(wishesURL).contains { $0["id"] as? String == "wish-me-long" && $0["owner"] as? String == "agent" }
                }
                try await session.visualClick("点击左栏标题旁的全部")
                try await session.visualClick("点击左栏已完成分组")
                try await check("07-expanded", "已完成分组已展开，完成项可辨认，个人发版愿望现在归 Agent，切换归属没有标记完成。")
                try await session.visualClick("点击左栏已完成分组再次收起")
                try await session.visualClick("点击右栏左上角返回全局雷达")
                try await session.resize(width: 1200, height: 660)
                try await check("08-compact", "已完成已折叠，较矮窗口下全局雷达无重叠且允许独立滚动。")
                try await session.scroll(xFraction: 0.87, yFraction: 0.8, deltaY: -500)
                try await check("08b-scrolled", "右栏已向下滚动，决策记录底部可见，左栏和总览标题保持原位。")
                try checkRecords()
                return "归属持久化且不改动推进图、决策记录"
            }
            try await session.step("英文空态与快速新建") {
                session.stop()
                let empty = data.appendingPathComponent("empty-brain")
                try FileManager.default.createDirectory(at: empty, withIntermediateDirectories: true)
                setenv("NORMA_BRAIN_DIR", empty.path, 1)
                try session.launch(language: "en", homeDirectory: home)
                try await session.resize(width: 1280, height: 800)
                try await enterWorkspaceStaff(session, wsName: wsName)
                try await check("09-empty", "英文空态包含目标与愿望、全局执行雷达、空进度环和筛选，标题及按钮互不挤压。")
                try await session.visualClick("点击左栏顶部的 Add a goal or wish 输入框")
                try await session.type("Review the launch notes")
                try await check("10-draft", "输入框下出现负责人和项目选项，顶部筛选仍可见。")
                try await session.shortcut(key: 36, modifiers: [])
                try await check("11-new", "英文新建愿望显示在左栏，右栏打开目标详情。")
                return "英文空态与新建完成"
            }
            return
        }

        try await session.step("运行中保护：运行中愿望菜单禁用删除且不中断任务") {
            try await session.visualClick("点击左侧「推进中的目标」下第二条愿望（标题含「执行中的核心同步压测」）最右侧的「⋯」三点菜单按钮")
            try await Task.sleep(nanoseconds: 350_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "running-protected-menu",
                    text: "弹出菜单正常展开在侧栏附近且未超出窗口；底部「删除愿望」呈置灰禁用状态，下方可见「任务执行中，暂不可删除」保护提示。"
                )
            ]), "02-menu-running-protected.png")
            try await session.shortcut(key: 53, modifiers: [])
            try await Task.sleep(nanoseconds: 250_000_000)
            let wishes = try readWishes(wishesURL)
            guard wishStatus(wishes, id: "wish-running") == "open" else {
                throw E2EError.product("运行中愿望状态被意外修改")
            }
            try checkRecords()
            try await check("02b-menu-closed", "Esc 已关闭菜单，原选中项保持，运行中愿望仍在。")
            return "运行中愿望删除入口受保护且未中断任何任务"
        }

        try await session.step("打开 Agent 愿望菜单与删除确认弹窗，核对标题/影响并取消") {
            try await session.visualClick("点击左侧「推进中的目标」第一条长标题 Agent 愿望（标题以「验证跨项目多端同步架构重构」开头）最右侧的「⋯」三点菜单按钮")
            try await Task.sleep(nanoseconds: 350_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "agent-menu-open",
                    text: "弹出菜单清晰展示「标记为已完成」「交给 Norma」以及分隔线下方带垃圾桶图标的红色「删除愿望」操作，菜单项对齐清晰无重叠。"
                )
            ]), "03-menu-open-agent.png")

            try await session.visualClick("点击弹出菜单中的红色「删除愿望」选项")
            try await Task.sleep(nanoseconds: 350_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "delete-confirm-modal",
                    text: "屏幕居中弹出删除确认弹窗，标题为「删除这条愿望？」，预览卡片内带「Agent」「已建图」徽章并完整多行折行展示超长愿望标题（无省略号截断），下方明确说明会移入「已删除」分组可随时恢复且保留关联推进图、对话和决策记录，右下角有「取消」和红色「确认删除」按钮。"
                )
            ]), "04-delete-confirm-modal-long.png")

            try await session.visualClick("点击删除确认弹窗右下角的「取消」按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            let wishes = try readWishes(wishesURL)
            guard wishStatus(wishes, id: "wish-agent-long") == "open" else {
                throw E2EError.product("点击取消后愿望被错误删除")
            }
            try await check("04b-cancelled", "取消后弹窗消失，原选中项、完整清单和推进图保持。")
            return "确认弹窗完整展示标题与影响，取消后状态保持不变"
        }

        try await session.step("确认删除 Agent 愿望与我的愿望，核对选中态迁移、提示条、推进图保留与已删除分组开合") {
            try await session.visualClick("点击左侧「推进中的目标」第一条长标题 Agent 愿望（标题以「验证跨项目多端同步架构重构」开头）最右侧的「⋯」三点菜单按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            try await session.visualClick("点击弹出菜单中的红色「删除愿望」选项")
            try await Task.sleep(nanoseconds: 300_000_000)
            try await session.visualClick("点击删除确认弹窗右下角的红色「确认删除」按钮")

            try await waitUntil("Agent 愿望软删除落盘") {
                let wishes = try readWishes(wishesURL)
                return wishStatus(wishes, id: "wish-agent-long") == "archived"
                    && wishPreviousStatus(wishes, id: "wish-agent-long") == "open"
            }
            try await Task.sleep(nanoseconds: 350_000_000)
            let toastFrame = try await session.capturePixels()
            try session.save(try await session.visualSnapshotCheck(toastFrame, [
                VisualCriterion(
                    id: "delete-toast-and-selection",
                    text: "长标题 Agent 愿望已从活跃清单移出，底部出现高对比度提示条（含「已删除」与右侧「恢复」按钮），左侧清单下方出现折叠的「▸ 已删除 (1)」，且选中态与右侧推进图已切换到剩余活跃愿望（不再高亮已删项）。"
                )
            ]), "05-deleted-toast-and-selection.png")

            try checkRecords()

            // 删除个人「我」愿望（验证我的和 Agent 愿望均可主动删除）。
            try await session.visualClick("点击左侧「愿望与待办」中长标题「我」愿望（标题以「我的个人发版前安全核对清单」开头）最右侧的「⋯」三点菜单按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            try await session.visualClick("点击弹出菜单中的红色「删除愿望」选项")
            try await Task.sleep(nanoseconds: 300_000_000)
            try await session.visualClick("点击删除确认弹窗右下角的红色「确认删除」按钮")
            try await waitUntil("我的愿望软删除落盘") {
                let wishes = try readWishes(wishesURL)
                return wishStatus(wishes, id: "wish-me-long") == "archived"
                    && wishPreviousStatus(wishes, id: "wish-me-long") == "open"
            }
            try await Task.sleep(nanoseconds: 350_000_000)

            // 展开「▸ 已删除 (2)」检查已删除行、长标题折行与保留推进图标签，再收起检查开合。
            try await session.visualClick("点击左侧愿望清单下方的「▸ 已删除 (2)」折叠按钮展开已删除分组")
            try await Task.sleep(nanoseconds: 350_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "deleted-section-expanded",
                    text: "「▾ 已删除 (2)」已展开，展示两条带删除线样式的已删除愿望（分别带「Agent」「保留推进图」与「我」标签），长标题完整多行折行无重叠，每条均有「恢复」按钮与右侧「⋯」菜单按钮。"
                )
            ]), "06-deleted-section-expanded.png")

            try await session.visualClick("点击「▾ 已删除 (2)」标题将其收起")
            try await Task.sleep(nanoseconds: 250_000_000)
            try await check("06b-collapsed", "已删除分组收起，只显示数量 2，活跃愿望仍可操作。")
            return "Agent 与个人愿望均成功软删除，关联推进图/记录完整保留，已删除分组开合正常"
        }

        try await session.step("重启持久化与 sapphire-night 深色主题下从已删除恢复") {
            session.stop()
            let persisted = try readWishes(wishesURL)
            guard wishStatus(persisted, id: "wish-agent-long") == "archived",
                  wishStatus(persisted, id: "wish-me-long") == "archived" else {
                throw E2EError.product("关闭应用后磁盘愿望删除状态未持久化")
            }
            try Catalog.seedSetting(database: database, key: "appearance.theme.v1", value: "sapphire-night")
            try session.launch(language: "zh-Hans", homeDirectory: home)
            try await session.resize(width: 1360, height: 840)
            try await enterWorkspaceStaff(session, wsName: wsName)
            try await Task.sleep(nanoseconds: 600_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "restarted-sapphire",
                    text: "重启并切到蓝宝石之夜深色主题后，已删除的两条愿望仍不在活跃列表中，底部显示折叠的「▸ 已删除 (2)」，整体文字、徽章和「⋯」按钮对比度清晰。"
                )
            ]), "07-restarted-sapphire-persisted.png")

            try await session.visualClick("点击左侧愿望清单底部的「▸ 已删除 (2)」展开已删除分组")
            try await Task.sleep(nanoseconds: 350_000_000)
            try await session.visualClick("点击已删除分组中带「Agent」和「保留推进图」标签那条愿望底部的蓝色「恢复」文字按钮")
            try await waitUntil("重启后恢复愿望落盘") {
                let wishes = try readWishes(wishesURL)
                return wishStatus(wishes, id: "wish-agent-long") == "open"
                    && wishMapID(wishes, id: "wish-agent-long") == "map-idle"
            }
            try await Task.sleep(nanoseconds: 450_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "restored-after-restart",
                    text: "长标题 Agent 愿望已恢复并重新选中在「推进中的目标」中，右侧面板立即恢复展示其完整的原推进图，底部「已删除」计数降为 (1)。"
                )
            ]), "08-restored-after-restart.png")
            try await session.visualClick("点击已删除分组中个人愿望的恢复按钮")
            try await waitUntil("个人愿望恢复") {
                wishStatus(try readWishes(wishesURL), id: "wish-me-long") == "open"
            }
            try await check("08b-restored-me", "个人愿望已恢复且选中，已删除分组消失。")
            try checkRecords()
            return "重启后删除状态持久保留，且恢复后准确重连原推进图"
        }

        try await session.step("删除最后一项进入空态 + 窄栏（graphite 主题，920px 与 720px 浮层侧栏）") {
            session.stop()
            try Catalog.seedSetting(database: database, key: "appearance.theme.v1", value: "graphite")
            try seedSingleLastWish(wsDir: wsDir, area: areas[0])
            try session.launch(language: "zh-Hans", homeDirectory: home)
            try await session.resize(width: 920, height: 760)
            try await enterWorkspaceStaff(session, wsName: wsName)
            try await Task.sleep(nanoseconds: 600_000_000)

            try await session.visualClick("点击左侧愿望清单中唯一一条长标题愿望最右侧的「⋯」三点菜单按钮")
            try await Task.sleep(nanoseconds: 300_000_000)
            try await session.visualClick("点击弹出菜单中的红色「删除愿望」选项")
            try await Task.sleep(nanoseconds: 350_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "narrow-delete-modal",
                    text: "在 920px 较窄窗口与石墨灰主题下，删除确认弹窗完整居中显示且留有左右边距，超长标题与影响说明清晰折行，按钮不被裁切。"
                )
            ]), "09-narrow-delete-modal.png")

            try await session.visualClick("点击删除确认弹窗右下角的红色「确认删除」按钮")
            try await waitUntil("最后一项软删除落盘") {
                let wishes = try readWishes(wishesURL)
                return wishStatus(wishes, id: "wish-agent-long") == "archived"
            }
            // 扩宽到 1360px 使右侧推进图栏完整可见，确认删除最后一项后左右两栏均进入干净空态、不误显已删推进图。
            try await session.resize(width: 1360, height: 840)
            try await Task.sleep(nanoseconds: 450_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "empty-after-last-delete-wide",
                    text: "在 1360px 宽窗石墨灰主题下，删除最后一项愿望后，左侧活跃清单清晰展示空态提示「还没有愿望，在上方输入一条开始规划。」，下方仍保留折叠的「▸ 已删除 (1)」，且右侧推进图区域显示空态（未错误展示已删除愿望的推进图节点）。"
                )
            ]), "10-empty-after-last-delete-wide.png")

            // 切换到右侧「决策记录」标签，确认关联决策记录完整保留且可读。
            try await session.visualClick("点击右侧面板顶部的「决策记录」标签页按钮")
            try await Task.sleep(nanoseconds: 350_000_000)
            try await check("10b-preserved-decisions", "右侧「决策记录」标签页完整保留了删除前关联推进图的里程碑决策记录，没有因愿望软删除而丢失。")

            // 缩窄到 720px 验证 `<760px` 窄栏浮层愿望清单抽屉（空态 + 展开已删除长标题折行）。
            try await session.resize(width: 720, height: 760)
            try await Task.sleep(nanoseconds: 350_000_000)
            try await session.visualClick("点击窗口顶部栏右侧的侧栏切换图标按钮，以窄窗浮层形式展开左侧愿望清单")
            try await Task.sleep(nanoseconds: 350_000_000)
            try await session.visualClick("点击浮层愿望清单中的「▸ 已删除 (1)」展开已删除愿望")
            try await Task.sleep(nanoseconds: 350_000_000)
            try session.save(try await session.visualCheck([
                VisualCriterion(
                    id: "narrow-overlay-drawer",
                    text: "720px 窄窗下浮层愿望清单完整展示空态文案以及展开的「▾ 已删除 (1)」，长标题折行清晰，保留推进图标签、「恢复」按钮与右侧「⋯」按钮均未裁切重叠。"
                )
            ]), "11-narrow-overlay-drawer-deleted.png")

            try checkRecords()
            let permissions = try FileManager.default.attributesOfItem(atPath: wsDir.path)[.posixPermissions] as? NSNumber
            guard let permissions else { throw E2EError.env("无法读取隔离目录权限") }
            defer { try? FileManager.default.setAttributes([.posixPermissions: permissions], ofItemAtPath: wsDir.path) }
            try FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: wsDir.path)
            try await session.visualClick("点击已删除愿望下方的恢复按钮")
            try await check("12-restore-error", "只读测试目录导致恢复失败，清单中显示可关闭的失败提示，原愿望仍在已删除分组内。")
            guard wishStatus(try readWishes(wishesURL), id: "wish-agent-long") == "archived" else {
                throw E2EError.product("写入失败后愿望状态改变")
            }
            try checkRecords()
            return "最后一项空态、窄窗弹窗与 720px 窄栏浮层抽屉全部通过"
        }
    }

    private static func enterWorkspaceStaff(_ session: Session, wsName: String) async throws {
        try await Task.sleep(nanoseconds: 650_000_000)
        try await session.visualClick("点击 \(wsName) 工作空间卡片下方的名称进入")
        try await session.visualClick("点击 Norma-AI-OS 项目卡片进入画布")
        try await session.visualClick("点击底栏最左侧的浅紫发圆形头像进入幕僚模式")
    }

    private static func installProjects(database: URL, workspaceName: String, data: URL) throws {
        for name in ["Norma-AI-OS", "norma-ios"] {
            let dir = data.appendingPathComponent(name, isDirectory: true)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            try ContentFixture.git(dir, ["init", "-q"])
            try Catalog.seedArea(database: database, workspaceName: workspaceName, root: dir, displayName: name)
        }
    }

    private static func seedFullWorkspace(brainRoot: URL, workspaceID: String, areas: [AreaRow], readyForReview: Bool) throws -> URL {
        let hash = SHA256.hash(data: Data(workspaceID.utf8)).map { String(format: "%02x", $0) }.joined()
        let wsDir = brainRoot.appendingPathComponent("workspaces/\(hash.prefix(16))", isDirectory: true)
        let mapsDir = wsDir.appendingPathComponent("maps", isDirectory: true)
        try FileManager.default.createDirectory(at: mapsDir, withIntermediateDirectories: true)
        let aMac = areas.first(where: { $0.displayName == "Norma-AI-OS" }) ?? areas[0]
        let aIos = areas.first(where: { $0.displayName == "norma-ios" }) ?? areas[0]
        let nowMs = Int64(Date().timeIntervalSince1970 * 1000)

        let sessionObj: [String: Any] = [
            "session_id": "ws-wish-e2e-session",
            "desktop_workspace_id": workspaceID,
            "memory_summary": "",
            "summary_watermark_seq": 0,
            "prompt_cursor_seq": 0,
            "last_message_seq": 0,
            "segment_index": 0,
            "round": 1,
            "active_proposals": [],
            "active_workers": [],
            "active_questions": [],
            "policy_overrides": [],
            "updated_at_ms": nowMs,
        ]
        try writeJSON(sessionObj, to: wsDir.appendingPathComponent("session.json"))

        let wishes: [[String: Any]] = [
            [
                "id": "wish-agent-long",
                "title": "验证跨项目多端同步架构重构与愿望删除确认弹窗超长标题在窄侧栏中的自然折行展示能力与推进图保留效果",
                "owner": "agent",
                "created_by": "user",
                "area_id": aMac.id,
                "project_name_snapshot": aMac.displayName,
                "status": "open",
                "map_id": "map-idle",
                "created_at_ms": nowMs - 3_000_000,
                "updated_at_ms": nowMs - 200_000,
            ],
            [
                "id": "wish-running",
                "title": "执行中的核心同步压测与并发校验任务",
                "owner": "agent",
                "created_by": "user",
                "area_id": aMac.id,
                "project_name_snapshot": aMac.displayName,
                "status": "open",
                "map_id": "map-running",
                "created_at_ms": nowMs - 2_000_000,
                "updated_at_ms": nowMs - 150_000,
            ],
            [
                "id": "wish-me-long",
                "title": "我的个人发版前安全核对清单与所有环境变量权限审计项目逐项人工复核确认记录",
                "owner": "me",
                "created_by": "user",
                "area_id": aIos.id,
                "project_name_snapshot": aIos.displayName,
                "status": "open",
                "created_at_ms": nowMs - 1_500_000,
                "updated_at_ms": nowMs - 100_000,
            ],
            [
                "id": "wish-done",
                "title": "已完成的基础日志清理",
                "owner": "agent",
                "created_by": "user",
                "area_id": aIos.id,
                "project_name_snapshot": aIos.displayName,
                "status": "done",
                "created_at_ms": nowMs - 5_000_000,
                "updated_at_ms": nowMs - 800_000,
            ],
        ]
        try writeJSON(wishes, to: wsDir.appendingPathComponent("wishes.json"))

        let idleMap: [String: Any] = [
            "id": "map-idle",
            "wish_id": "wish-agent-long",
            "area_id": aMac.id,
            "destination_id": "dest_idle",
            "destination_summary": "跨项目多端同步架构验收完成",
            "notes": "保留推进图验证夹具",
            "revision": 2,
            "execution_approved": readyForReview,
            "updated_at_ms": nowMs - 120_000,
            "decisions_so_far": [
                [
                    "node_id": "n_audit",
                    "title": "梳理存储边界",
                    "summary": "确认软删除仅更新 wishes.json，保留地图与决策记录。",
                    "artifact_refs": [],
                    "resolved_at_ms": nowMs - 1_000_000,
                ]
            ],
            "nodes": [
                [
                    "id": "n_audit",
                    "title": "梳理存储边界",
                    "question_or_goal": "核对锁与原子写入",
                    "category": "research",
                    "actor": "ai",
                    "status": "done",
                    "area_id": aMac.id,
                    "project_name_snapshot": aMac.displayName,
                    "blocked_by": [],
                    "resolution_summary": "已确认并发锁与版本号方案",
                    "updated_by": "staff",
                ],
                [
                    "id": "n_impl",
                    "title": "实现菜单与弹窗",
                    "question_or_goal": "落地愿望行菜单与软删除恢复",
                    "category": "execution",
                    "actor": "ai",
                    "status": readyForReview ? "done" : "ready",
                    "area_id": aMac.id,
                    "project_name_snapshot": aMac.displayName,
                    "blocked_by": ["n_audit"],
                    "updated_by": "staff",
                ],
                [
                    "id": "dest_idle",
                    "title": "验收上线",
                    "question_or_goal": "全态视觉验收通过",
                    "category": "destination",
                    "actor": "hitl",
                    "status": readyForReview ? "ready" : "pending",
                    "area_id": aMac.id,
                    "project_name_snapshot": aMac.displayName,
                    "blocked_by": ["n_impl"],
                    "updated_by": "staff",
                ],
            ],
        ]
        try writeJSON(idleMap, to: mapsDir.appendingPathComponent("map-idle.json"))

        let runningMap: [String: Any] = [
            "id": "map-running",
            "wish_id": "wish-running",
            "area_id": aMac.id,
            "destination_id": "dest_run",
            "destination_summary": "核心同步压测完成",
            "notes": "运行中保护验证夹具",
            "revision": 1,
            "updated_at_ms": nowMs - 80_000,
            "decisions_so_far": [],
            "nodes": [
                [
                    "id": "n_run",
                    "title": "运行并发压测",
                    "question_or_goal": "正在执行中",
                    "category": "execution",
                    "actor": "ai",
                    // 启动恢复会重置中断的 running 节点。待用户确认的任务跨重启仍受保护。
                    "status": "waiting_hitl",
                    "dispatch_id": "Daisy",
                    "area_id": aMac.id,
                    "project_name_snapshot": aMac.displayName,
                    "blocked_by": [],
                    "updated_by": "runtime",
                ],
                [
                    "id": "dest_run",
                    "title": "输出压测报告",
                    "question_or_goal": "压测达标",
                    "category": "destination",
                    "actor": "hitl",
                    "status": "pending",
                    "area_id": aMac.id,
                    "project_name_snapshot": aMac.displayName,
                    "blocked_by": ["n_run"],
                    "updated_by": "staff",
                ],
            ],
        ]
        try writeJSON(runningMap, to: mapsDir.appendingPathComponent("map-running.json"))

        let decision: [String: Any] = [
            "id": "dec-keep-1",
            "at_ms": nowMs - 900_000,
            "desktop_workspace_id": workspaceID,
            "kind": "map_milestone",
            "actor": "staff",
            "state": "info",
            "area_id": aMac.id,
            "project_name": aMac.displayName,
            "title": "milestone:create",
            "detail": "nodes=3",
            "map_ref": ["map_id": "map-idle", "node_id": "dest_idle"],
            "autonomous": true,
        ]
        let decLine = try String(decoding: JSONSerialization.data(withJSONObject: decision), as: UTF8.self) + "\n"
        try Data(decLine.utf8).write(to: wsDir.appendingPathComponent("staff_decisions.jsonl"))
        return wsDir
    }

    private static func seedSingleLastWish(wsDir: URL, area: AreaRow) throws {
        let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
        let wishes: [[String: Any]] = [
            [
                "id": "wish-agent-long",
                "title": "最后一条超长测试愿望用于验收窄栏删除确认弹窗折行与删除后进入空态的表现效果",
                "owner": "agent",
                "created_by": "user",
                "area_id": area.id,
                "project_name_snapshot": area.displayName,
                "status": "open",
                "map_id": "map-idle",
                "created_at_ms": nowMs - 500_000,
                "updated_at_ms": nowMs - 100_000,
            ]
        ]
        try writeJSON(wishes, to: wsDir.appendingPathComponent("wishes.json"))
    }

    private static func writeJSON(_ obj: Any, to url: URL) throws {
        let data = try JSONSerialization.data(withJSONObject: obj, options: [.prettyPrinted, .sortedKeys])
        try data.write(to: url)
    }

    private static func readWishes(_ url: URL) throws -> [[String: Any]] {
        let data = try Data(contentsOf: url)
        return (try JSONSerialization.jsonObject(with: data) as? [[String: Any]]) ?? []
    }

    private static func wishStatus(_ wishes: [[String: Any]], id: String) -> String? {
        wishes.first(where: { ($0["id"] as? String) == id })?["status"] as? String
    }

    private static func wishPreviousStatus(_ wishes: [[String: Any]], id: String) -> String? {
        wishes.first(where: { ($0["id"] as? String) == id })?["previous_status"] as? String
    }

    private static func wishMapID(_ wishes: [[String: Any]], id: String) -> String? {
        wishes.first(where: { ($0["id"] as? String) == id })?["map_id"] as? String
    }

    private static func waitUntil(_ label: String, timeout: TimeInterval = 15, _ predicate: () throws -> Bool) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if try predicate() { return }
            try await Task.sleep(nanoseconds: 200_000_000)
        }
        throw E2EError.product("超时未满足条件：\(label)")
    }
}
