//! ui — 壳层（依赖 gpui）：可复用组件与主题。
//!
//! GUI 控件优先使用 [`component`]（`gpui-component`），非必要不要用 `div()` 重复造轮子。
pub mod i18n;
pub mod icons;
pub mod theme;

rust_i18n::i18n!("locales", fallback = "en");

pub use theme::{Theme, ThemeId};

/// Longbridge [`gpui-base`](https://longbridge.github.io/gpui-kit/) 基础原语层（如 `SelectableText`、`InputBaseState`）。
pub use gpui_kit::base;

/// Longbridge [`gpui-component`](https://longbridge.github.io/gpui-kit/) 组件库。
///
/// 常用入口：`component::button::Button`、`component::input`、`component::dialog` 等。
pub use gpui_kit::component;

/// 经由 `gpui-kit`（`gpui_platform`）构造桌面 `Application`，避免业务 crate 直接依赖 `gpui-kit`。
pub fn application() -> gpui::Application {
    gpui_kit::application()
}

use gpui::{rgba, App, Global};

struct GpuiComponentInitialized;

impl Global for GpuiComponentInitialized {}

/// 初始化 `gpui-component`（主题、全局状态、组件 actions）。
///
/// 在 `Application::run` / `TestAppContext` 入口尽早调用；可重复调用（幂等）。
pub fn init_components(cx: &mut App) {
    if cx.has_global::<GpuiComponentInitialized>() {
        return;
    }
    gpui_kit::init(cx);
    cx.set_global(GpuiComponentInitialized);
}

/// 让 gpui-component 使用 Norma 当前主题，而不是 macOS 的系统明暗外观。
///
/// gpui-component 的 Input 会直接读取全局 `foreground` / `muted_foreground`，
/// 不会继承调用方容器的文字颜色；因此自定义浅色主题必须在构造窗口内容前同步。
pub fn sync_component_theme(id: ThemeId, cx: &mut App) {
    init_components(cx);

    let theme = Theme::for_id(id);
    let mode = if id.is_dark() {
        component::ThemeMode::Dark
    } else {
        component::ThemeMode::Light
    };
    // 先把其余组件 token 切到同一明暗基线，避免 danger / success 等未覆盖色仍残留系统主题。
    component::Theme::change(mode, None, cx);
    component::Theme::update(cx, |component_theme| {
        let colors = &mut component_theme.colors;
        colors.background = rgba(theme.canvas_from).into();
        colors.foreground = rgba(theme.text_primary).into();
        colors.muted = rgba(with_alpha(theme.text_primary, 0x0d)).into();
        colors.muted_foreground = rgba(theme.text_secondary).into();
        colors.border = rgba(theme.node_stroke).into();
        colors.input = rgba(theme.node_stroke).into();
        colors.caret = rgba(theme.accent).into();
        // 0x52 / 0xff ≈ 32%：保持 macOS 选择高亮可辨，同时不遮住选中文本。
        colors.selection = rgba(with_alpha(theme.accent, 0x52)).into();
        colors.ring = rgba(theme.focused_stroke).into();
        colors.link = rgba(theme.accent).into();
        colors.link_hover = rgba(with_alpha(theme.accent, 0xe8)).into();
        colors.link_active = rgba(with_alpha(theme.accent, 0xc8)).into();
        let primary: gpui::Hsla = rgba(theme.accent).into();
        // Mix 64/255 ≈ 25% for hover, 128/255 ≈ 50% for pressed.
        // The former 12/255 blend changed silver by only two RGB levels.
        let primary_hover: gpui::Hsla =
            rgba(primary_state_fill(theme.accent, 64, id.is_dark())).into();
        let primary_active: gpui::Hsla =
            rgba(primary_state_fill(theme.accent, 128, id.is_dark())).into();
        // Bright dark-theme accents need a dark foreground (silver/champagne included).
        let primary_foreground: gpui::Hsla = rgba(if id.is_dark() {
            theme.canvas_from
        } else {
            0xffffffff
        })
        .into();
        colors.primary = primary;
        colors.primary_hover = primary_hover;
        colors.primary_active = primary_active;
        colors.primary_foreground = primary_foreground;
        // gpui-component 1.0 reads button_primary* / button_secondary* tokens directly
        // and does not re-derive them from primary* / secondary* inside Theme::update.
        colors.button_primary = primary;
        colors.button_primary_hover = primary_hover;
        colors.button_primary_active = primary_active;
        colors.button_primary_foreground = primary_foreground;
        let secondary: gpui::Hsla = rgba(with_alpha(theme.text_primary, 0x14)).into();
        let secondary_hover: gpui::Hsla = rgba(with_alpha(theme.text_primary, 0x20)).into();
        let secondary_active: gpui::Hsla = rgba(with_alpha(theme.text_primary, 0x2c)).into();
        let secondary_foreground: gpui::Hsla = rgba(theme.text_primary).into();
        colors.secondary = secondary;
        colors.secondary_hover = secondary_hover;
        colors.secondary_active = secondary_active;
        colors.secondary_foreground = secondary_foreground;
        colors.button_secondary = secondary;
        colors.button_secondary_hover = secondary_hover;
        colors.button_secondary_active = secondary_active;
        colors.button_secondary_foreground = secondary_foreground;
        colors.popover = rgba(theme.panel_high).into();
        colors.popover_foreground = rgba(theme.text_primary).into();
    });
}

// Filled-button feedback stays opaque, so its text contrast does not depend on wallpaper.
fn primary_state_fill(color: u32, amount: u32, dark: bool) -> u32 {
    let target = if dark { 255 } else { 0 };
    let mut mixed = 255;
    for shift in [24, 16, 8] {
        mixed |= ((((color >> shift) & 255) * (255 - amount) + target * amount) / 255) << shift;
    }
    mixed
}

const fn with_alpha(color: u32, alpha: u8) -> u32 {
    (color & 0xffffff00) | alpha as u32
}

#[cfg(test)]
#[path = "../tests/unit/gpui_component_tests.rs"]
mod gpui_component_tests;
