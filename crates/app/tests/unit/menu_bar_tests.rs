use crate::menu_bar::{menu_bar_spec, MenuItemSpec};

/// 原生菜单栏：应用、文件、编辑、布局和帮助命令必须按 macOS 信息架构分组。
///
/// 数据构造（含关键数值的推导过程）：
///   顶级菜单数 = 5：Norma OS / File / Edit / Layout / Help
///   应用菜单动作数 = 3：Check for Updates… + Settings… + Quit Norma OS
///   File 直接项数 = 4：New 子菜单 + separator + Open Project… + Clone GitHub Repository…
///   New 子菜单动作数 = 9：窗口 1 + 卡片 3 + Agent 5
///   New 子菜单 separator 数 = 2：Workspace→Cards、Cards→Agents
///
/// 执行过程（逐步说明系统如何处理）：
///   1. `menu_bar_spec()` 产出与 GPUI 原生 Menu 一一对应的纯描述。
///   2. 读取顶级菜单及 File › New 的项目顺序。
///   3. 分别检查应用级、文件创建、编辑和布局命令的正负边界。
///
/// 预期结果：
///   - 断言 A：应用菜单按系统惯例先提供 Check for Updates…，再提供 Settings…。
///   - 断言 B：File › New 保留窗口、三类卡片和五类 Agent，且两条分隔线表达三组语义。
///   - 断言 C：Copy 只位于 Edit，布局命令只位于 Layout，避免与创建动作混排。
///   - 断言 D：Help 只提供可重复打开的 Feature Guide…，不混入创建或布局动作。
#[test]
fn test_menu_bar_groups_application_file_edit_and_layout_commands() {
    let menus = menu_bar_spec();
    let top_level_names: Vec<_> = menus.iter().map(|menu| menu.label).collect();

    assert_eq!(
        top_level_names,
        vec!["Norma OS", "File", "Edit", "Layout", "Help"],
        "顶级菜单必须按应用、文件、编辑、布局、帮助五组排列，Help 入口不能缺失"
    );
    assert!(
        !top_level_names.contains(&"Window"),
        "当前没有可管理窗口列表时不应渲染空 Window 菜单"
    );

    let app_menu = &menus[0];
    assert_eq!(
        item_labels(&app_menu.items),
        vec![
            "Check for Updates…",
            "Settings…",
            "—",
            "Services",
            "—",
            "Quit Norma OS"
        ],
        "Norma OS 菜单必须把系统熟悉的 Check for Updates… 放在 Settings… 之前"
    );
    assert!(
        !item_labels(&app_menu.items).contains(&"New Terminal"),
        "New Terminal 不应继续混在 Norma OS 应用菜单中"
    );
    assert!(
        !item_labels(&app_menu.items).contains(&"Update Now"),
        "应用菜单不应发明自定义 Update Now 文案或跳过 Sparkle 的标准检查流程"
    );

    let file_menu = &menus[1];
    assert_eq!(
        item_labels(&file_menu.items),
        vec!["New", "—", "Open Project…", "Clone GitHub Repository…",],
        "File 菜单应保留 New 子菜单，并并列提供本地打开与 GitHub 克隆入口"
    );
    let MenuItemSpec::Submenu {
        items: new_items, ..
    } = &file_menu.items[0]
    else {
        panic!("File 的第一项必须是 New 子菜单");
    };
    assert_eq!(
        item_labels(new_items),
        vec![
            "New Window",
            "—",
            "New Terminal",
            "New Browser",
            "Preview File…",
            "—",
            "New Claude Agent",
            "New Codex Agent",
            "New Cursor Agent",
            "New Grok Agent",
            "New OpenCode Agent",
            "New InfCode Agent",
            "New Kimi Agent",
            "New ZCode Agent",
            "New Pi Agent",
            "New Hermes Agent",
            "New Antigravity Agent",
        ],
        "New 子菜单必须按 Workspace、Cards、Agents 三组排列，且 Cursor/Grok/OpenCode/InfCode 以及 Kimi/ZCode/Pi/Hermes/Antigravity 入口不能缺失"
    );
    assert!(
        !item_labels(new_items).contains(&"Open Project…"),
        "Open Project… 是 File 级文件入口，不应错误归入创建子菜单"
    );
    assert!(
        !item_labels(new_items).contains(&"Clone GitHub Repository…"),
        "Clone GitHub Repository… 是 File 级项目入口，不应错误归入卡片创建子菜单"
    );

    assert_eq!(
        item_labels(&menus[2].items),
        vec!["Copy"],
        "Copy 应迁移到标准 Edit 菜单，且本次不扩张其他编辑语义"
    );
    assert_eq!(
        item_labels(&menus[3].items),
        vec!["Reflow Layout", "Toggle Master Layout"],
        "布局菜单必须保留现有两种布局操作且顺序稳定"
    );
    assert!(
        !item_labels(&menus[3].items).contains(&"Copy"),
        "Copy 不应出现在 Layout 菜单，避免编辑与空间排布概念混淆"
    );
    assert_eq!(
        item_labels(&menus[4].items),
        vec!["Feature Guide…"],
        "Help 菜单必须提供永久可重复打开的 Feature Guide… 入口"
    );
    assert!(
        !item_labels(&menus[4].items).contains(&"New Terminal")
            && !item_labels(&menus[4].items).contains(&"Reflow Layout"),
        "Help 菜单不应混入卡片创建或画布布局动作"
    );
}

fn item_labels(items: &[MenuItemSpec]) -> Vec<&'static str> {
    items
        .iter()
        .map(|item| match item {
            MenuItemSpec::Action { label, .. }
            | MenuItemSpec::Submenu { label, .. }
            | MenuItemSpec::System { label } => *label,
            MenuItemSpec::Separator => "—",
        })
        .collect()
}

/// 「编辑 → 复制」必须是标准 Copy 菜单项，原生网页获得焦点时才能响应 ⌘C。
///
/// 数据构造（含关键数值的推导过程）：
///   原生菜单栏 = `menu_bar()`，Edit 菜单当前只含 1 个动作（Copy），其余菜单都不含 Copy。
///
/// 执行过程（逐步说明系统如何处理）：
///   1. 构造原生菜单栏，遍历所有菜单项。
///   2. 收集 `os_action == Some(Copy)` 的项及其所在菜单。
///   3. 读取其动作名，确认仍派发 `CopyCardContent`。
///
/// 预期结果：
///   - 断言 A：恰好 1 个标准 Copy 项。若为 0，菜单项选择器不是 `copy:`，
///     焦点在 WKWebView 时 ⌘C 不会走响应链，右抽屉网页内容无法复制。
///   - 断言 B：它的动作是 `CopyCardContent`，焦点在 GPUI（终端选区）时仍走原有复制逻辑。
#[test]
fn test_edit_copy_is_a_standard_os_copy_item_dispatching_copy_card_content() {
    use crate::app::CopyCardContent;
    use gpui::{Action, MenuItem, OsAction};

    let mut copies = Vec::new();
    for menu in crate::menu_bar::menu_bar() {
        for item in menu.items {
            if let MenuItem::Action {
                action,
                os_action: Some(OsAction::Copy),
                ..
            } = item
            {
                copies.push(action.name().to_string());
            }
        }
    }

    assert_eq!(
        copies.len(),
        1,
        "必须恰好有一个标准 Copy 菜单项（selector copy:），实际 {copies:?}"
    );
    assert_eq!(
        copies[0],
        CopyCardContent.name(),
        "标准 Copy 项必须仍派发 CopyCardContent，终端选区复制才不退化"
    );
}
