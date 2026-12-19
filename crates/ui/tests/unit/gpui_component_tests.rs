//! gpui-component 集成冒烟：确认 init 与 Button 构造在钉死的 gpui 0.3.0 / gpui-kit 1.0.0 下可用。

use crate::component::button::Button;
use gpui::{rgba, TestAppContext};

use crate::{init_components, sync_component_theme, Theme, ThemeId};

/// 场景：在 headless TestAppContext 中初始化组件库并构造带 label 的 Button。
///
/// 数据构造：空 TestAppContext；Button id `"smoke"`，label `"OK"`。
/// 执行过程：`init_components` → 再次 `init_components`（幂等）→ `Button::new(...).label(...)`。
/// 预期结果：
///   - 正断言：两次 init 不 panic；Button 可构造
///   - 负断言：init 标记全局已存在（第二次走早退，不会二次 `set_global` panic）
#[test]
fn init_components_is_idempotent_and_button_constructs() {
    let cx = TestAppContext::single();
    cx.update(|cx| {
        init_components(cx);
        assert!(
            cx.has_global::<crate::component::Theme>(),
            "首次 init 后应安装 gpui-component Theme 全局状态"
        );
        init_components(cx);
        let _button = Button::new("smoke").label("OK");
    });
}

/// 克隆输入框主题同步：浅色 Norma 主题必须覆盖组件库残留的深色正文色。
///
/// 数据构造（含关键数值的推导过程）：
///   stale foreground = `0xffffffff`（深色系统主题使用的白色正文）
///   stale muted      = `0xffffff80`（白色、50% alpha 的占位文字）
///   Paper Blue input = `Theme::paper_blue()`（浅色克隆弹窗实际使用的主题）
///
/// 执行过程（逐步说明系统如何处理）：
///   1. 初始化 gpui-component 全局主题。
///   2. 注入深色系统主题残留的白色正文与占位色，复现浅色弹窗中的低对比度前置状态。
///   3. 调用 Norma 主题同步入口，再读取组件库实际用于 Input 绘制的颜色。
///
/// 预期结果：
///   - 正断言：Input 正文色等于 Norma 的 `text_primary`，占位色等于 `text_secondary`。
///   - 正断言：光标色等于 Norma 的强调色，选择色使用同一强调色。
///   - 负断言：Input 正文色不再是复现用的纯白色。
#[test]
fn sync_component_theme_aligns_input_text_with_norma_theme() {
    let cx = TestAppContext::single();
    cx.update(|cx| {
        init_components(cx);
        let norma_theme = Theme::paper_blue();
        let component_theme = crate::component::Theme::global_mut(cx);
        component_theme.colors.foreground = rgba(0xffffffff).into();
        component_theme.colors.muted_foreground = rgba(0xffffff80).into();

        sync_component_theme(ThemeId::PaperBlue, cx);

        let component_theme = crate::component::Theme::global(cx);
        assert_eq!(
            component_theme.colors.foreground,
            rgba(norma_theme.text_primary).into(),
            "克隆输入框的非空正文必须使用 Norma 当前主题的 text_primary"
        );
        assert_eq!(
            component_theme.colors.muted_foreground,
            rgba(norma_theme.text_secondary).into(),
            "克隆输入框的占位文字必须使用 Norma 当前主题的 text_secondary"
        );
        assert_eq!(
            component_theme.colors.caret,
            rgba(norma_theme.accent).into(),
            "克隆输入框的光标必须使用 Norma 当前主题的强调色"
        );
        assert_eq!(
            component_theme.colors.selection,
            rgba((norma_theme.accent & 0xffffff00) | 0x52).into(),
            "克隆输入框的选择色必须使用约 32% alpha 的 Norma 强调色"
        );
        assert_eq!(
            component_theme.mode,
            crate::component::ThemeMode::Light,
            "Paper Blue 必须把组件主题切换到 Light，不能继续沿用 macOS 深色外观"
        );
        assert_ne!(
            component_theme.colors.foreground,
            rgba(0xffffffff).into(),
            "浅色克隆弹窗的正文色不得继续沿用深色系统主题的纯白色"
        );
        assert_eq!(
            component_theme.tokens.foreground,
            gpui::Hsla::from(rgba(norma_theme.text_primary)).into(),
            "sync_component_theme 必须通过 Theme::update 同步 tokens，供 Dialog/Button/Input 读取"
        );
        assert_eq!(
            cx.global::<crate::base::Theme>().appearance,
            crate::base::ThemeAppearance::Light,
            "sync_component_theme 必须同步 gpui-base 全局主题明暗"
        );
    });
}

/// 场景：gpui-kit 1.0 使用 rust-i18n 4.x，Norma ui 使用 3.x；切换语言须同时更新两套全局 locale。
///
/// 数据构造：初始切到 `Locale::En`，再切到 `Locale::ZhCn`，最后恢复 `Locale::En`。
/// 执行过程：依次调用 `Locale::apply()` 并读取 `Locale::current()` 与 `crate::component::locale()`。
///
/// 预期结果：
///   - 正断言：切到 `ZhCn` 后 `Locale::current() == ZhCn` 且 `component::locale() == "zh-CN"`。
///   - 负断言：产品 locale 不得停留在 `"en"`。
#[test]
fn locale_apply_updates_both_ui_and_component_i18n() {
    use crate::i18n::Locale;
    use std::sync::Mutex;
    static LOCALE_LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCALE_LOCK.lock().expect("获取 locale 测试锁");
    Locale::En.apply();
    Locale::ZhCn.apply();
    assert_eq!(
        Locale::current(),
        Locale::ZhCn,
        "Norma ui 自身的 rust-i18n 3.x locale 必须同步切到 zh-CN"
    );
    assert_eq!(
        &*crate::component::locale(),
        "zh-CN",
        "gpui-component 1.0 的 rust-i18n 4.x locale 必须同步切到 zh-CN"
    );
    assert_ne!(
        Locale::current(),
        Locale::En,
        "应用 zh-CN 后产品 locale 不得停留在英文"
    );
    Locale::En.apply();
    assert_eq!(
        Locale::current(),
        Locale::En,
        "恢复 en 后 ui locale 应回到 En"
    );
    assert_eq!(
        &*crate::component::locale(),
        "en",
        "恢复 en 后 component locale 应回到 en"
    );
}

/// 场景：深色主题的浅亮强调按钮不能继续叠白色文字。
/// 数据构造：遍历六套产品主题，取组件实际 primary 与 primary_foreground；4.5 为小字对比下限。
/// 执行过程：同步主题，再以 WCAG sRGB 亮度计算最终不透明前后景对比。
/// 预期结果：六套主题均达到 4.5:1，尤其墨黑银灰按钮不出现白字。
#[test]
fn dark_accent_button_foregrounds_remain_readable() {
    fn luminance(color: gpui::Hsla) -> f32 {
        let rgba: gpui::Rgba = color.into();
        let [r, g, b] = [rgba.r, rgba.g, rgba.b].map(|v| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        r * 0.2126 + g * 0.7152 + b * 0.0722
    }
    let cx = TestAppContext::single();
    cx.update(|cx| {
        for id in ThemeId::ALL {
            sync_component_theme(id, cx);
            let component_theme = crate::component::Theme::global(cx);
            let foreground = luminance(component_theme.colors.button_primary_foreground);
            for token in [
                component_theme.tokens.button_primary,
                component_theme.tokens.button_primary_hover,
                component_theme.tokens.button_primary_active,
            ] {
                assert_eq!(
                    token.background,
                    gpui::Background::from(token.color),
                    "{id:?} button_primary token.background 必须同步为纯色"
                );
                let background = luminance(token.color);
                let ratio =
                    (background.max(foreground) + 0.05) / (background.min(foreground) + 0.05);
                assert!(
                    ratio >= 4.5,
                    "{id:?} 强调按钮对比应至少 4.5:1，实际 {ratio}"
                );
            }
            assert_ne!(
                component_theme.tokens.button_primary.color,
                component_theme.colors.button_primary_foreground,
                "{id:?} 文字不能融入强调底色"
            );
        }
    });
}

/// 场景：主操作按钮的 hover 与 pressed 必须在六套当前主题中有可辨认的亮度变化。
///
/// 数据构造：读取组件真正使用的 rest/hover/active RGB；最低通道差 = 9 / 255。
///   旧墨黑银灰 hover 仅变化 2 / 255，真实 staff E2E 已判定不可辨认。
/// 执行过程：逐个同步当前主题，比较 rest→hover 和 hover→pressed 的最大通道差。
/// 预期结果：两次变化均至少 9 / 255；hover、pressed 保持不透明，不能靠壁纸碰巧可见。
#[test]
fn primary_button_feedback_is_visible_across_current_themes() {
    fn distance(a: gpui::Hsla, b: gpui::Hsla) -> f32 {
        let a: gpui::Rgba = a.into();
        let b: gpui::Rgba = b.into();
        (a.r - b.r)
            .abs()
            .max((a.g - b.g).abs())
            .max((a.b - b.b).abs())
    }
    let cx = TestAppContext::single();
    cx.update(|cx| {
        for id in ThemeId::ALL {
            sync_component_theme(id, cx);
            let tokens = &crate::component::Theme::global(cx).tokens;
            let rest = tokens.button_primary.color;
            let hover = tokens.button_primary_hover.color;
            let active = tokens.button_primary_active.color;
            // 9 levels out of 255 rejects the observed 2-level silver hover.
            let minimum = 9.0 / 255.0;
            assert!(
                distance(rest, hover) >= minimum,
                "{id:?} hover 必须明显区别于静止状态"
            );
            assert!(
                distance(hover, active) >= minimum,
                "{id:?} pressed 不能与 hover 近似相同"
            );
            assert_eq!(hover.a, 1.0, "{id:?} hover 不得透出壁纸");
            assert_eq!(active.a, 1.0, "{id:?} pressed 不得透出壁纸");
        }
    });
}
