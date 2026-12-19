use super::MultisoulApp;
use gpui::rgba;
use norma::protocol::{MapNodeCategory, NodeStatus, NodeWorkerState};
use ui::component::button::ButtonCustomVariant;
use ui::icons::with_alpha;

/// 知识地图节点的完整语义色组（全部由当前 6 套深色主题推导，无单色板硬编码）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MapNodePalette {
    pub fill: u32,
    pub border: u32,
    pub bar: u32,
    pub badge_bg: u32,
    pub badge_fg: u32,
}

/// 将半透明前景表面合成到不透明底色上，确保幕僚不透明容器完整保留各套深色主题色相。
pub(crate) fn composite_opaque(base: u32, over: u32) -> u32 {
    let alpha = (over & 0xff) as f32 / 255.0;
    let inv = 1.0 - alpha;
    let mix = |shift: u32| -> u32 {
        let b = ((base >> shift) & 0xff) as f32;
        let o = ((over >> shift) & 0xff) as f32;
        (o * alpha + b * inv).round().clamp(0.0, 255.0) as u32
    };
    (mix(24) << 24) | (mix(16) << 16) | (mix(8) << 8) | 0xff
}

/// 按权重混合两个不透明 `0xRRGGBBAA` 颜色（`t = 0.0` 返回 `a`，`t = 1.0` 返回 `b`）。
pub(crate) fn blend_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let mix = |shift: u32| -> u32 {
        let ca = ((a >> shift) & 0xff) as f32;
        let cb = ((b >> shift) & 0xff) as f32;
        (ca * inv + cb * t).round().clamp(0.0, 255.0) as u32
    };
    (mix(24) << 24) | (mix(16) << 16) | (mix(8) << 8) | 0xff
}

/// 从任意 `ui::Theme` 推导幕僚不透明表面色阶与语义强调色（适配 `ThemeId::ALL` 全部 6 套深色主题）。
pub(crate) fn derive_staff_theme(base: ui::Theme) -> ui::Theme {
    if base.is_light() {
        return ui::Theme {
            graphite: 0xf0f4f9ff,
            panel: 0xffffffff,
            panel_high: 0xe9eef6ff,
            text_primary: 0x202124ff,
            text_secondary: 0x626975ff,
            text_tertiary: 0x747b85ff,
            accent_cyan: 0x0b57d0ff,
            accent_warm: 0x845500ff,
            accent_violet: 0x536a94ff,
            success: 0x267342ff,
            ..base
        };
    }
    let graphite = (base.graphite & 0xffffff00) | 0xff;
    let raw_panel = composite_opaque(graphite, base.panel);
    let panel = blend_rgb(graphite, raw_panel, 0.85);
    let raw_high = composite_opaque(panel, base.panel_high);
    let panel_high = blend_rgb(raw_high, base.text_primary, 0.04);
    let text_primary = composite_opaque(panel_high, base.text_primary);
    let text_secondary = blend_rgb(
        composite_opaque(panel_high, base.text_secondary),
        text_primary,
        0.15,
    );
    let text_tertiary = blend_rgb(
        composite_opaque(panel_high, base.text_tertiary),
        text_primary,
        0.38,
    );
    ui::Theme {
        graphite,
        panel,
        panel_high,
        text_primary,
        text_secondary,
        text_tertiary,
        accent: base.accent,
        accent_cyan: base.accent_cyan,
        accent_warm: base.accent_warm,
        accent_violet: base.accent_violet,
        success: base.success,
        destructive: base.destructive,
        ..base
    }
}

/// 为知识地图节点计算与当前深色主题协调的填充、边框、左侧 3px 语义条与徽标色（徽标文本均提亮确保 WCAG >= 4.5:1）。
pub(crate) fn map_node_palette(
    theme: ui::Theme,
    category: MapNodeCategory,
    status: NodeStatus,
    worker_state: Option<NodeWorkerState>,
) -> MapNodePalette {
    let base = theme.panel_high;
    let tint_badge = |accent: u32| -> (u32, u32) {
        (
            blend_rgb(base, accent, 0.16),
            blend_rgb(accent, theme.text_primary, 0.42),
        )
    };
    if category == MapNodeCategory::Destination {
        let accent = theme.accent_warm;
        let (badge_bg, badge_fg) = tint_badge(accent);
        return MapNodePalette {
            fill: blend_rgb(base, accent, 0.11),
            border: with_alpha(accent, 150),
            bar: accent,
            badge_bg,
            badge_fg,
        };
    }
    if category == MapNodeCategory::Fog && status != NodeStatus::Done {
        let accent = theme.accent_violet;
        let (badge_bg, badge_fg) = tint_badge(accent);
        return MapNodePalette {
            fill: blend_rgb(base, accent, 0.09),
            border: with_alpha(accent, 135),
            bar: accent,
            badge_bg,
            badge_fg,
        };
    }
    if status == NodeStatus::Running && worker_state == Some(NodeWorkerState::FinishedPendingReview)
    {
        let accent = theme.accent_violet;
        let (badge_bg, badge_fg) = tint_badge(accent);
        return MapNodePalette {
            fill: blend_rgb(base, accent, 0.10),
            border: with_alpha(accent, 155),
            bar: accent,
            badge_bg,
            badge_fg,
        };
    }
    match status {
        NodeStatus::Done => {
            let (badge_bg, badge_fg) = tint_badge(theme.success);
            MapNodePalette {
                fill: blend_rgb(base, theme.success, 0.08),
                border: with_alpha(theme.success, 100),
                bar: theme.success,
                badge_bg,
                badge_fg,
            }
        }
        NodeStatus::Running => {
            let (badge_bg, badge_fg) = tint_badge(theme.accent_cyan);
            MapNodePalette {
                fill: blend_rgb(base, theme.accent_cyan, 0.09),
                border: with_alpha(theme.accent_cyan, 145),
                bar: theme.accent_cyan,
                badge_bg,
                badge_fg,
            }
        }
        NodeStatus::Ready => {
            let (badge_bg, badge_fg) = tint_badge(theme.accent);
            MapNodePalette {
                fill: blend_rgb(base, theme.accent, 0.08),
                border: with_alpha(theme.accent, 170),
                bar: theme.accent,
                badge_bg,
                badge_fg,
            }
        }
        NodeStatus::WaitingHitl => {
            let (badge_bg, badge_fg) = tint_badge(theme.accent_warm);
            MapNodePalette {
                fill: blend_rgb(base, theme.accent_warm, 0.11),
                border: with_alpha(theme.accent_warm, 160),
                bar: theme.accent_warm,
                badge_bg,
                badge_fg,
            }
        }
        NodeStatus::Failed => {
            let (badge_bg, badge_fg) = tint_badge(theme.destructive);
            MapNodePalette {
                fill: blend_rgb(base, theme.destructive, 0.11),
                border: with_alpha(theme.destructive, 165),
                bar: theme.destructive,
                badge_bg,
                badge_fg,
            }
        }
        NodeStatus::Pending | NodeStatus::Excluded => MapNodePalette {
            fill: blend_rgb(theme.panel, base, 0.55),
            border: with_alpha(theme.text_primary, 38),
            bar: with_alpha(theme.text_tertiary, 165),
            badge_bg: with_alpha(theme.text_primary, 22),
            badge_fg: theme.text_secondary,
        },
    }
}

impl MultisoulApp {
    /// 从当前选定主题派生幕僚不透明表面色阶与语义强调色，确保 6 套深色主题均清晰和谐。
    pub(crate) fn staff_theme(&self) -> ui::Theme {
        derive_staff_theme(self.theme)
    }

    pub(crate) fn staff_button_style(&self, selected: bool, cx: &gpui::App) -> ButtonCustomVariant {
        let theme = self.staff_theme();
        let tint = with_alpha(theme.accent_cyan, if selected { 44 } else { 0 });
        ButtonCustomVariant::new(cx)
            .color(rgba(tint).into())
            .foreground(
                rgba(if selected {
                    theme.accent_cyan
                } else {
                    theme.text_primary
                })
                .into(),
            )
            .hover(rgba(with_alpha(theme.text_primary, 24)).into())
            .active(rgba(with_alpha(theme.accent_cyan, 60)).into())
    }

    /// 中性填充：次要但可点的操作，不与主按钮抢色。
    pub(crate) fn staff_neutral_style(&self, cx: &gpui::App) -> ButtonCustomVariant {
        let theme = self.staff_theme();
        ButtonCustomVariant::new(cx)
            .color(rgba(with_alpha(theme.text_primary, 20)).into())
            .foreground(rgba(theme.text_primary).into())
            .hover(rgba(with_alpha(theme.text_primary, 34)).into())
            .active(rgba(with_alpha(theme.text_primary, 48)).into())
    }

    /// 文字链接：无底色，主色文字，悬停时淡底。
    pub(crate) fn staff_link_style(&self, cx: &gpui::App) -> ButtonCustomVariant {
        let theme = self.staff_theme();
        ButtonCustomVariant::new(cx)
            .color(rgba(with_alpha(theme.accent_cyan, 0)).into())
            .foreground(rgba(theme.accent_cyan).into())
            .hover(rgba(with_alpha(theme.accent_cyan, 24)).into())
            .active(rgba(with_alpha(theme.accent_cyan, 40)).into())
    }

    pub(crate) fn staff_primary_style(&self, cx: &gpui::App) -> ButtonCustomVariant {
        let theme = self.staff_theme();
        ButtonCustomVariant::new(cx)
            .color(rgba(theme.accent_cyan).into())
            .foreground(
                rgba(if self.theme.is_light() {
                    0xffffffff
                } else {
                    theme.graphite
                })
                .into(),
            )
            .hover(rgba(with_alpha(theme.accent_cyan, 230)).into())
            .active(rgba(with_alpha(theme.accent_cyan, 200)).into())
    }

    /// 危险操作按钮（例如停止 Worker）。
    pub(crate) fn staff_danger_style(&self, cx: &gpui::App) -> ButtonCustomVariant {
        let theme = self.staff_theme();
        ButtonCustomVariant::new(cx)
            .color(rgba(with_alpha(theme.destructive, 32)).into())
            .foreground(rgba(theme.destructive).into())
            .hover(rgba(with_alpha(theme.destructive, 52)).into())
            .active(rgba(with_alpha(theme.destructive, 72)).into())
    }

    /// 中性表面添加附件按钮（与原型一致，移除旧亮蓝实心圆）。
    pub(crate) fn staff_image_attach_style(&self, cx: &gpui::App) -> ButtonCustomVariant {
        let theme = self.staff_theme();
        ButtonCustomVariant::new(cx)
            .color(rgba(with_alpha(theme.text_primary, 22)).into())
            .foreground(rgba(theme.text_primary).into())
            .hover(rgba(with_alpha(theme.text_primary, 38)).into())
            .active(rgba(with_alpha(theme.text_primary, 54)).into())
    }

    /// 缩略图角上的移除钮：浅底深色叉，压在图片上仍能看清。
    pub(crate) fn staff_image_remove_style(&self, cx: &gpui::App) -> ButtonCustomVariant {
        ButtonCustomVariant::new(cx)
            .color(rgba(0xf4f4f5ff).into())
            .foreground(rgba(0x1c1c1eff).into())
            .hover(rgba(0xffffffff).into())
            .active(rgba(0xd4d4d8ff).into())
    }

    /// Material tonal container for primary creation controls; label colors follow active theme.
    pub(crate) fn staff_tonal_style(&self, cx: &gpui::App) -> ButtonCustomVariant {
        let (container, on_container) = self.staff_tonal_colors();
        ButtonCustomVariant::new(cx)
            .color(rgba(container).into())
            .foreground(rgba(on_container).into())
            .hover(rgba(with_alpha(container, 220)).into())
            .active(rgba(with_alpha(container, 190)).into())
    }

    pub(crate) fn staff_tonal_colors(&self) -> (u32, u32) {
        let theme = self.staff_theme();
        if self.theme.is_light() {
            (0xd3e3fdff, 0x041e49ff)
        } else {
            (
                blend_rgb(theme.panel_high, theme.accent_cyan, 0.28),
                theme.text_primary,
            )
        }
    }

    pub(crate) fn staff_panel_top(&self) -> f32 {
        crate::app::chrome::TOP_BAR_HEIGHT
    }
}
