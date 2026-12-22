use super::MultisoulApp;
use gpui::{rgba, StyleRefinement, Styled};
use norma::protocol::{MapNodeCategory, NodeStatus, NodeWorkerState};
use ui::component::button::ButtonCustomVariant;
use ui::icons::with_alpha;

// 仅常驻面板透出壁纸，浮层和卡片沿用不透明主题色。
pub(super) fn workspace_panel(color: u32) -> u32 {
    with_alpha(color, 48)
}

pub(super) fn workspace_scrim(theme: ui::Theme) -> u32 {
    if theme.is_light() {
        with_alpha(theme.graphite, 64)
    } else {
        // 纯白壁纸最亮处降至 #3d3d3d，六套深色主题的小字对比度均达到 4.5:1。
        0x000000c2
    }
}

pub(super) fn reply_style(theme: ui::Theme) -> ui::component::text::TextViewStyle {
    ui::component::text::TextViewStyle::default().table_head(
        StyleRefinement::default()
            .bg(rgba(theme.panel_high))
            .text_color(rgba(theme.text_primary)),
    )
}

/// 知识地图节点的完整语义色组（全部由当前 6 套深色主题推导，无单色板硬编码）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MapNodePalette {
    pub fill: u32,
    pub border: u32,
    pub bar: u32,
    pub badge_bg: u32,
    pub badge_fg: u32,
    pub dashed: bool,
}

/// 工作空间项目脉冲圆点调色板（跨 6 套深色主题保持高辨识度）。
pub(crate) fn project_dot_color(theme: ui::Theme, index: usize) -> u32 {
    let palette = [
        theme.accent_cyan,
        theme.accent_violet,
        theme.success,
        theme.accent_warm,
        theme.accent,
    ];
    palette[index % palette.len()]
}

/// 知识地图节点类别独立色（与状态色解耦：调研青、拍板琥珀、原型紫、执行绿、迷雾紫、终点蓝）。
pub(crate) fn category_badge_colors(theme: ui::Theme, category: MapNodeCategory) -> (u32, u32) {
    let accent = match category {
        MapNodeCategory::Research => theme.accent_cyan,
        MapNodeCategory::Grilling => theme.accent_warm,
        MapNodeCategory::Prototype => theme.accent_violet,
        MapNodeCategory::Execution => theme.success,
        MapNodeCategory::Fog => theme.accent_violet,
        MapNodeCategory::Destination => theme.accent,
    };
    let bg = blend_rgb(theme.panel_high, accent, 0.18);
    let fg = if theme.is_light() {
        accent
    } else {
        blend_rgb(accent, theme.text_primary, 0.36)
    };
    (bg, fg)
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
    let panel = blend_rgb(graphite, raw_panel, 0.90);
    let raw_high = composite_opaque(panel, base.panel_high);
    let panel_high = blend_rgb(raw_high, base.text_primary, 0.06);
    let text_primary = composite_opaque(panel_high, base.text_primary);
    let text_secondary = blend_rgb(
        composite_opaque(panel_high, base.text_secondary),
        text_primary,
        0.18,
    );
    let text_tertiary = blend_rgb(
        composite_opaque(panel_high, base.text_tertiary),
        text_primary,
        0.40,
    );
    // 区分选中/前沿蓝（accent）与运行中青色（accent_cyan），贴合 Wayfinder 色阶层次。
    let accent = blend_rgb(base.accent, 0xa8c7faff, 0.45);
    ui::Theme {
        graphite,
        panel,
        panel_high,
        text_primary,
        text_secondary,
        text_tertiary,
        accent,
        accent_cyan: base.accent_cyan,
        accent_warm: base.accent_warm,
        accent_violet: base.accent_violet,
        success: base.success,
        destructive: base.destructive,
        ..base
    }
}

/// 为知识地图节点计算与当前深色主题协调的整卡表面色、语义边框、虚线标记与状态色。
pub(crate) fn map_node_palette(
    theme: ui::Theme,
    category: MapNodeCategory,
    status: NodeStatus,
    worker_state: Option<NodeWorkerState>,
) -> MapNodePalette {
    let base = theme.panel;
    let tint_badge = |accent: u32| -> (u32, u32) {
        (
            blend_rgb(base, accent, 0.18),
            if theme.is_light() {
                accent
            } else {
                blend_rgb(accent, theme.text_primary, 0.42)
            },
        )
    };
    if category == MapNodeCategory::Destination {
        let accent = if status == NodeStatus::Done {
            theme.success
        } else {
            theme.accent
        };
        let (badge_bg, badge_fg) = tint_badge(accent);
        return MapNodePalette {
            fill: blend_rgb(base, accent, 0.16),
            border: with_alpha(accent, 155),
            bar: accent,
            badge_bg,
            badge_fg,
            dashed: false,
        };
    }
    if category == MapNodeCategory::Fog && status != NodeStatus::Done {
        let accent = theme.accent_violet;
        let (badge_bg, badge_fg) = tint_badge(accent);
        return MapNodePalette {
            fill: blend_rgb(base, accent, 0.10),
            border: with_alpha(accent, 145),
            bar: accent,
            badge_bg,
            badge_fg,
            dashed: true,
        };
    }
    if status == NodeStatus::Running && worker_state == Some(NodeWorkerState::FinishedPendingReview)
    {
        let accent = theme.accent_violet;
        let (badge_bg, badge_fg) = tint_badge(accent);
        return MapNodePalette {
            fill: blend_rgb(base, accent, 0.12),
            border: with_alpha(accent, 165),
            bar: accent,
            badge_bg,
            badge_fg,
            dashed: false,
        };
    }
    match status {
        NodeStatus::Done => {
            let (badge_bg, badge_fg) = tint_badge(theme.success);
            MapNodePalette {
                fill: blend_rgb(base, theme.success, 0.10),
                border: with_alpha(theme.success, 105),
                bar: theme.success,
                badge_bg,
                badge_fg,
                dashed: false,
            }
        }
        NodeStatus::Running => {
            let (badge_bg, badge_fg) = tint_badge(theme.accent_cyan);
            MapNodePalette {
                fill: blend_rgb(base, theme.accent_cyan, 0.11),
                border: with_alpha(theme.accent_cyan, 150),
                bar: theme.accent_cyan,
                badge_bg,
                badge_fg,
                dashed: false,
            }
        }
        NodeStatus::Ready => {
            let (badge_bg, badge_fg) = tint_badge(theme.accent);
            MapNodePalette {
                fill: blend_rgb(base, theme.accent, 0.13),
                border: with_alpha(theme.accent, 200),
                bar: theme.accent,
                badge_bg,
                badge_fg,
                dashed: false,
            }
        }
        NodeStatus::WaitingHitl => {
            let (badge_bg, badge_fg) = tint_badge(theme.accent_warm);
            MapNodePalette {
                fill: blend_rgb(base, theme.accent_warm, 0.13),
                border: with_alpha(theme.accent_warm, 190),
                bar: theme.accent_warm,
                badge_bg,
                badge_fg,
                dashed: false,
            }
        }
        NodeStatus::Failed => {
            let (badge_bg, badge_fg) = tint_badge(theme.destructive);
            MapNodePalette {
                fill: blend_rgb(base, theme.destructive, 0.13),
                border: with_alpha(theme.destructive, 180),
                bar: theme.destructive,
                badge_bg,
                badge_fg,
                dashed: false,
            }
        }
        NodeStatus::Pending | NodeStatus::Excluded => MapNodePalette {
            fill: blend_rgb(theme.graphite, base, 0.72),
            border: with_alpha(theme.text_primary, 46),
            bar: with_alpha(theme.text_tertiary, 165),
            badge_bg: with_alpha(theme.text_primary, 22),
            badge_fg: theme.text_secondary,
            dashed: true,
        },
    }
}

impl MultisoulApp {
    /// 从当前选定主题派生幕僚不透明表面色阶与语义强调色，确保 6 套深色主题均清晰和谐。
    pub(crate) fn staff_theme(&self) -> ui::Theme {
        derive_staff_theme(self.theme)
    }

    pub(crate) fn staff_panel_subtle(&self) -> u32 {
        let t = self.staff_theme();
        if self.theme.is_light() {
            0xf6f8fbff
        } else {
            blend_rgb(t.graphite, t.panel, 0.52)
        }
    }

    pub(crate) fn staff_field(&self) -> u32 {
        let t = self.staff_theme();
        if self.theme.is_light() {
            0xeef2f8ff
        } else {
            blend_rgb(t.panel, t.panel_high, 0.65)
        }
    }

    pub(crate) fn staff_raised(&self) -> u32 {
        let t = self.staff_theme();
        if self.theme.is_light() {
            0xffffffff
        } else {
            blend_rgb(t.panel_high, t.text_primary, 0.10)
        }
    }

    pub(crate) fn staff_line_strong(&self) -> u32 {
        let t = self.staff_theme();
        with_alpha(t.text_primary, if self.theme.is_light() { 42 } else { 40 })
    }

    pub(crate) fn staff_selected_bg(&self) -> u32 {
        with_alpha(self.staff_theme().accent, 42)
    }

    pub(crate) fn staff_selected_line(&self) -> u32 {
        with_alpha(self.staff_theme().accent, 96)
    }

    pub(crate) fn staff_button_style(&self, selected: bool, cx: &gpui::App) -> ButtonCustomVariant {
        let theme = self.staff_theme();
        let tint = with_alpha(theme.accent, if selected { 44 } else { 0 });
        ButtonCustomVariant::new(cx)
            .color(rgba(tint).into())
            .foreground(
                rgba(if selected {
                    theme.accent
                } else {
                    theme.text_primary
                })
                .into(),
            )
            .hover(rgba(with_alpha(theme.text_primary, 24)).into())
            .active(rgba(with_alpha(theme.accent, 60)).into())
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
            .color(rgba(with_alpha(theme.accent, 0)).into())
            .foreground(rgba(theme.accent).into())
            .hover(rgba(with_alpha(theme.accent, 24)).into())
            .active(rgba(with_alpha(theme.accent, 40)).into())
    }

    pub(crate) fn staff_primary_style(&self, cx: &gpui::App) -> ButtonCustomVariant {
        let theme = self.staff_theme();
        ButtonCustomVariant::new(cx)
            .color(rgba(theme.accent).into())
            .foreground(
                rgba(if self.theme.is_light() {
                    0xffffffff
                } else {
                    0x0b2447ff
                })
                .into(),
            )
            .hover(rgba(with_alpha(theme.accent, 232)).into())
            .active(rgba(with_alpha(theme.accent, 200)).into())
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
