//! ui icons — 顶栏图标枚举与渲染辅助。GPUI svg() 按 asset 路径加载嵌入的 SVG 文件。

use gpui::{px, rgba, svg, SharedString, Styled};

/// Color alpha helper: replace the low byte of a 0xRRGGBBAA color with `alpha`.
pub fn with_alpha(color: u32, alpha: u8) -> u32 {
    (color & 0xffffff00) | u32::from(alpha)
}

/// Toolbar icon variants. Each maps to an embedded SVG asset path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarIcon {
    Layout,
    Scroll,
    Plus,
    Terminal,
    Browser,
    Claude,
    Codex,
    Cursor,
    Grok,
    OpenCode,
    InfCode,
    Kimi,
    ZCode,
    Pi,
    Hermes,
    Antigravity,
    Preview,
    Settings,
    Workspaces,
}

impl ToolbarIcon {
    /// Asset path resolved via the app's AssetSource (wired in crates/app/src/assets.rs).
    pub fn asset_path(self) -> &'static str {
        match self {
            ToolbarIcon::Layout => "icons/toolbar-layout.svg",
            ToolbarIcon::Scroll => "icons/toolbar-scroll.svg",
            ToolbarIcon::Plus => "icons/toolbar-plus.svg",
            ToolbarIcon::Terminal => "icons/toolbar-terminal.svg",
            ToolbarIcon::Browser => "icons/toolbar-browser.svg",
            ToolbarIcon::Claude => "icons/toolbar-claude.svg",
            ToolbarIcon::Codex => "icons/toolbar-codex.svg",
            ToolbarIcon::Cursor => "icons/toolbar-cursor.svg",
            ToolbarIcon::Grok => "icons/toolbar-grok.svg",
            ToolbarIcon::OpenCode => "icons/toolbar-opencode.svg",
            ToolbarIcon::InfCode => "icons/toolbar-infcode.svg",
            ToolbarIcon::Kimi => "icons/toolbar-kimi.svg",
            ToolbarIcon::ZCode => "icons/toolbar-zcode.svg",
            ToolbarIcon::Pi => "icons/toolbar-pi.svg",
            ToolbarIcon::Hermes => "icons/toolbar-hermes.svg",
            ToolbarIcon::Antigravity => "icons/toolbar-antigravity.svg",
            ToolbarIcon::Preview => "icons/toolbar-preview.svg",
            ToolbarIcon::Settings => "icons/toolbar-settings.svg",
            ToolbarIcon::Workspaces => "icons/toolbar-workspaces.svg",
        }
    }
}

/// Render a toolbar icon as a GPUI Svg element sized `size` px and tinted `color` (0xRRGGBBAA).
pub fn toolbar_icon(icon: ToolbarIcon, color: u32, size: f32) -> gpui::Svg {
    svg()
        .path(SharedString::from(icon.asset_path()))
        .text_color(rgba(color))
        .w(px(size))
        .h(px(size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// 工具栏图标必须分别指向唯一的 SVG。
    /// 数据构造：取 variants 中的全部图标和 expected 中的对应路径。
    /// 执行过程：逐项核对路径格式与精确值，再用 HashSet 去重。
    /// 预期结果：路径符合 `icons/toolbar-<name>.svg`，去重后数量与图标数相等。
    #[test]
    fn toolbar_icon_asset_paths_are_unique_and_well_formed() {
        let variants = [
            ToolbarIcon::Layout,
            ToolbarIcon::Scroll,
            ToolbarIcon::Plus,
            ToolbarIcon::Terminal,
            ToolbarIcon::Browser,
            ToolbarIcon::Claude,
            ToolbarIcon::Codex,
            ToolbarIcon::Cursor,
            ToolbarIcon::Grok,
            ToolbarIcon::OpenCode,
            ToolbarIcon::InfCode,
            ToolbarIcon::Kimi,
            ToolbarIcon::ZCode,
            ToolbarIcon::Pi,
            ToolbarIcon::Hermes,
            ToolbarIcon::Antigravity,
            ToolbarIcon::Preview,
            ToolbarIcon::Settings,
            ToolbarIcon::Workspaces,
        ];
        // expected len = 12 个旧图标 + 1 个工作空间图标 + 6 个新增 Agent 图标 = 19。
        let expected: [(&ToolbarIcon, &str); 19] = [
            (&ToolbarIcon::Layout, "icons/toolbar-layout.svg"),
            (&ToolbarIcon::Scroll, "icons/toolbar-scroll.svg"),
            (&ToolbarIcon::Plus, "icons/toolbar-plus.svg"),
            (&ToolbarIcon::Terminal, "icons/toolbar-terminal.svg"),
            (&ToolbarIcon::Browser, "icons/toolbar-browser.svg"),
            (&ToolbarIcon::Claude, "icons/toolbar-claude.svg"),
            (&ToolbarIcon::Codex, "icons/toolbar-codex.svg"),
            (&ToolbarIcon::Cursor, "icons/toolbar-cursor.svg"),
            (&ToolbarIcon::Grok, "icons/toolbar-grok.svg"),
            (&ToolbarIcon::OpenCode, "icons/toolbar-opencode.svg"),
            (&ToolbarIcon::InfCode, "icons/toolbar-infcode.svg"),
            (&ToolbarIcon::Kimi, "icons/toolbar-kimi.svg"),
            (&ToolbarIcon::ZCode, "icons/toolbar-zcode.svg"),
            (&ToolbarIcon::Pi, "icons/toolbar-pi.svg"),
            (&ToolbarIcon::Hermes, "icons/toolbar-hermes.svg"),
            (&ToolbarIcon::Antigravity, "icons/toolbar-antigravity.svg"),
            (&ToolbarIcon::Preview, "icons/toolbar-preview.svg"),
            (&ToolbarIcon::Settings, "icons/toolbar-settings.svg"),
            (&ToolbarIcon::Workspaces, "icons/toolbar-workspaces.svg"),
        ];

        for v in &variants {
            let path = v.asset_path();
            assert!(
                path.starts_with("icons/toolbar-"),
                "path {:?} for {:?} must start with \"icons/toolbar-\"",
                path,
                v
            );
            assert!(
                path.ends_with(".svg"),
                "path {:?} for {:?} must end with \".svg\"",
                path,
                v
            );
        }

        for (variant, want) in expected.iter() {
            assert_eq!(
                variant.asset_path(),
                *want,
                "variant {:?} must map to its exact expected asset path",
                variant
            );
        }

        let set: HashSet<&'static str> = variants.iter().map(|v| v.asset_path()).collect();
        assert_eq!(
            set.len(),
            variants.len(),
            "all {} toolbar icon variants must map to distinct asset paths; got {} unique paths",
            variants.len(),
            set.len()
        );
    }

    /// with_alpha 颜色辅助：用新 alpha 替换 0xRRGGBBAA 的低字节，保留高位 RGB。
    /// 数据构造：
    ///   base color  = 0x10203040 (R=0x10 G=0x20 B=0x30 A=0x40)
    ///   new alpha   = 0xFF
    ///   mask        = 0xffffff00 (清零低字节，保留高 24 位 = RRGGBB)
    ///   expected    = (0x10203040 & 0xffffff00) | 0xFF = 0x102030FF
    /// 执行过程：
    ///   1. with_alpha(0x10203040, 0xFF) → 位运算保留 RGB，替换 alpha 字节
    ///   2. 结果应为 0x102030FF
    /// 预期结果：
    ///   - 正断言：替换后 RGB 分量不变（0x102030 保留）
    ///   - 正断言：alpha 字节被替换为 0xFF
    #[test]
    fn with_alpha_replaces_low_byte_preserving_rgb() {
        let result = with_alpha(0x10203040, 0xFF);
        assert_eq!(
            result, 0x102030FF,
            "with_alpha must replace alpha byte (0x40 -> 0xFF) while keeping 0x102030 RGB"
        );
        assert_eq!(
            with_alpha(0x10203040, 0x00),
            0x10203000,
            "with_alpha with alpha=0 must zero the low byte"
        );
    }
}
