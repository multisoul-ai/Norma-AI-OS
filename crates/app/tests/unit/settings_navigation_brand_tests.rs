use super::*;
use crate::assets::{EmbeddedAssets, APP_ICON_ASSET, APP_LOGO_ASSET};
use gpui::{px, size, AppContext, AssetSource, TestAppContext};

/// Settings 品牌脚注元数据：必须复用软件图标，并从当前 app crate 的编译版本生成版本号。
///
/// 数据构造（含关键数值的推导过程）：
///   product name = "Norma OS"（Packager.toml 的 product-name）
///   compiled version = env!("CARGO_PKG_VERSION")（当前 app crate 版本）
///   app icon = APP_ICON_ASSET = "icons/app-icon.png"
///   launchpad logo = APP_LOGO_ASSET = "icons/logo.png"（不同用途，不应混用）
///
/// 执行过程（逐步说明系统如何处理）：
///   1. 调用 `settings_brand_metadata()` 读取设置侧栏的品牌展示数据。
///   2. 比较产品名与 Norma OS 的正式名称。
///   3. 比较版本与 Cargo 在编译期注入的当前 app 版本。
///   4. 比较图标路径与现有软件 icon，并排除 Launchpad 产品 logo。
///
/// 预期结果：
///   - 正断言：产品名、当前编译版本、软件 icon 均精确匹配单一事实来源。
///   - 负断言：版本不得回退为占位值，图标不得误用 Launchpad logo。
#[test]
fn test_settings_brand_metadata_uses_compiled_app_identity() {
    let brand = settings_brand_metadata();

    assert_eq!(
        brand.product_name, "Norma OS",
        "Settings 左下角应显示正式产品名 Norma OS"
    );
    assert_eq!(
        brand.version,
        env!("CARGO_PKG_VERSION"),
        "Settings 版本号必须等于当前 app crate 的编译版本，不能手工维护"
    );
    assert_eq!(
        brand.icon_asset, APP_ICON_ASSET,
        "Settings 品牌脚注必须复用当前软件 icon"
    );
    assert_ne!(
        brand.version, "0.0.0",
        "Settings 版本号不得显示占位值 0.0.0"
    );
    assert_ne!(
        brand.icon_asset, APP_LOGO_ASSET,
        "Settings 应显示软件 icon，不应误用 Launchpad 的独立产品 logo"
    );
}

/// 场景：设置页左下角品牌图标 `APP_ICON_ASSET` 必须是无透明留白的全出血正方形，避免与圆角边框叠加露出空隙。
/// 数据构造：
///   - `APP_ICON_ASSET` = `"icons/app-icon.png"`，最小分辨率要求 `>= 80px`（40pt × 2x Retina）。
///   - `APP_LOGO_ASSET` = `"icons/logo.png"`，保留给标题栏/起始页无边框独立展示的预裁圆角图。
/// 执行过程：
///   1. 从 `EmbeddedAssets` 加载 `APP_ICON_ASSET` 并用 `image::load_from_memory` 解码为 RGBA8。
///   2. 校验宽高相等且不低于 80px，遍历全部像素计算最小 alpha。
///   3. 对照 `APP_LOGO_ASSET` 字节，确认两份资源不再共用带透明边距的旧 PNG。
/// 预期结果：
///   - 正断言：图标是 >= 80px 的正方形，所有像素（含四边与四角）alpha 均为 255，无透明留白或预裁圆角。
///   - 负断言：`APP_ICON_ASSET` 不得包含任何半透明/全透明像素，也不得与预裁圆角的 `APP_LOGO_ASSET` 字节相同。
#[test]
fn test_settings_brand_icon_asset_is_full_bleed_square_without_transparent_padding() {
    let assets = EmbeddedAssets;
    let icon_bytes = assets
        .load(APP_ICON_ASSET)
        .expect("读取设置页品牌图标资产不应失败")
        .expect("设置页品牌图标资产必须存在");
    let logo_bytes = assets
        .load(APP_LOGO_ASSET)
        .expect("读取标题栏 logo 资产不应失败")
        .expect("标题栏 logo 资产必须存在");

    let decoded = image::load_from_memory(&icon_bytes)
        .expect("设置页品牌图标应为可解码的 PNG")
        .to_rgba8();
    let (width, height) = decoded.dimensions();
    assert_eq!(width, height, "设置页品牌图标必须是 1:1 正方形");
    assert!(
        width >= 80,
        "设置页品牌图标尺寸至少 80px 以覆盖 40pt @2x 显示，实际为 {width}px"
    );

    let min_alpha = decoded
        .pixels()
        .map(|pixel| pixel[3])
        .min()
        .expect("非空图像必须包含像素");
    assert_eq!(
        min_alpha, 255,
        "设置页品牌图标必须全出血不透明（最小 alpha=255），不能带透明边距或预裁圆角导致容器内未填满"
    );
    assert_ne!(
        icon_bytes.as_ref(),
        logo_bytes.as_ref(),
        "设置页圆角边框内使用的 app-icon 不得继续复用带透明留白的独立 logo.png"
    );
}

/// 场景：设置页在常规侧栏与紧凑侧栏下，左下角品牌图标都直接以 `img` 铺满自身圆角边框尺寸，不被父级边框缩进，也不与更新按钮重叠。
/// 数据构造：
///   - 常规桌面窗口 = 1280×800（面板 896×560，Sidebar，品牌图标 40×40px，圆角 12px）。
///   - 紧凑侧栏窗口 = 760×760（面板 696×532，CompactSidebar，品牌图标 36×36px，圆角 10px）。
///   - 隔离 SQLite 数据目录，打开设置面板后真实布局与绘制。
/// 执行过程：
///   1. 在 `TestAppContext` 中创建 `MultisoulApp` 并打开设置页，分别在 1280×800 和 760×760 下绘制。
///   2. 检查 `settings-brand-icon`、`settings-brand-footer`、`settings-check-for-updates` 的实际布局矩形。
///   3. 校验 `brand.rs` 将 `settings-brand-icon` 直接挂在 `img(brand.icon_asset)` 上并自绘圆角与 1px 描边（不包一层 `border_1()` 外框缩小子图）。
/// 预期结果：
///   - 正断言：常规态图标精确为 40×40、紧凑态精确为 36×36，位于脚注容器内且在更新按钮左侧无重叠。
///   - 正断言：`img` 元素直接拥有 `settings-brand-icon`、自绘 `.rounded(px(icon_radius))`、`ObjectFit::Cover` 与 `.border_1()`。
///   - 负断言：不得保留外层 `div().id("settings-brand-icon")...border_1().child(img(...))` 导致子图内缩 2px 且圆角半径失配。
#[test]
fn test_settings_brand_icon_renders_full_bounds_across_sidebar_sizes() {
    let source = include_str!("../../src/settings/navigation/brand.rs");
    assert!(
        source.contains("img(brand.icon_asset)")
            && source.contains(".id(\"settings-brand-icon\")")
            && source.contains(".object_fit(ObjectFit::Cover)")
            && source.contains(".rounded(px(icon_radius))")
            && !source.contains("div()\n                        .id(\"settings-brand-icon\")"),
        "settings-brand-icon 应由 img 自身绘制圆角与边框以铺满整个容器，避免外层 border_1 div 内缩子图并造成四角留缝"
    );

    let temp = tempfile::tempdir().expect("应创建独立测试目录");
    let paths = storage::DatabasePaths::isolated_test(temp.path());
    let store = storage::AppStore::initialize(&paths).expect("应初始化隔离存储");
    let mut test = TestAppContext::single();
    let mut host = None;
    let (_, cx) = test.add_window_view(|window, cx| {
        let entity = cx.new(|cx| MultisoulApp::new_with_database_context(cx, paths, store));
        host = Some(entity.clone());
        ui::component::Root::new(entity, window, cx)
    });
    let host = host.expect("应创建真实设置宿主");
    host.update_in(cx, |app, _window, cx| app.toggle_settings_panel(cx));
    cx.run_until_parked();

    for (win_w, win_h, expected_icon) in [(1280.0_f32, 800.0_f32, 40.0_f32), (760.0, 760.0, 36.0)] {
        cx.simulate_resize(size(px(win_w), px(win_h)));
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let footer = cx
            .debug_bounds("settings-brand-footer")
            .expect("设置侧栏必须渲染品牌脚注");
        let icon = cx
            .debug_bounds("settings-brand-icon")
            .expect("品牌脚注必须渲染品牌图标");
        let update_button = cx
            .debug_bounds("settings-check-for-updates")
            .expect("品牌脚注必须渲染检查更新按钮");

        assert!(
            (f32::from(icon.size.width) - expected_icon).abs() <= 0.5
                && (f32::from(icon.size.height) - expected_icon).abs() <= 0.5,
            "窗口 {win_w}×{win_h} 下品牌图标必须保持 {expected_icon}×{expected_icon} 正方形，实际为 {:?}×{:?}",
            icon.size.width,
            icon.size.height
        );
        assert!(
            icon.left() >= footer.left()
                && icon.right() <= footer.right()
                && icon.top() >= footer.top()
                && icon.bottom() <= footer.bottom(),
            "窗口 {win_w}×{win_h} 下品牌图标必须完全落在脚注容器内，无裁切溢出"
        );
        assert!(
            icon.right() < update_button.left(),
            "窗口 {win_w}×{win_h} 下品牌图标不得与检查更新按钮重叠"
        );
    }
}
