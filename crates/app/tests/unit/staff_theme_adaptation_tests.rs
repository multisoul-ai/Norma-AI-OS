use super::appearance::{
    composite_opaque, derive_staff_theme, map_node_palette, workspace_panel, workspace_scrim,
};
use norma::protocol::{MapNodeCategory, NodeStatus, NodeWorkerState};
use std::collections::HashSet;
use ui::ThemeId;

/// 场景：愿望清单小字直接叠在遮罩上。对六套深色主题用最亮的纯白壁纸合成，
/// 按 WCAG 的 sRGB 相对亮度公式检查普通字号的最低对比度 4.5:1。
#[test]
fn staff_small_text_stays_legible_on_white_wallpaper() {
    fn luminance(color: u32) -> f32 {
        let [r, g, b, _] = color.to_be_bytes().map(|value| {
            let c = f32::from(value) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    for id in ThemeId::ALL {
        let theme = derive_staff_theme(ui::Theme::for_id(id));
        let base = composite_opaque(0xffffffff, workspace_scrim(theme));
        let ratio = (luminance(theme.text_tertiary) + 0.05) / (luminance(base) + 0.05);
        assert!(ratio >= 4.5, "{id:?} 纯白壁纸下小字对比度仅 {ratio:.2}:1");
    }
}

/// 场景：壁纸应透过幕僚常驻面板，卡片仍须遮住其下的内容。
/// 数据与执行：对现行主题和旧浅色主题，分别在纯黑、纯白壁纸上叠加阅读层和面板。
/// 预期：两种壁纸产生不同的面板颜色，覆盖卡片后颜色一致。
#[test]
fn staff_panels_show_wallpaper_but_cards_stay_opaque() {
    for id in ThemeId::ALL.into_iter().chain([
        ThemeId::PaperBlue,
        ThemeId::LinenSage,
        ThemeId::SilverViolet,
    ]) {
        let theme = derive_staff_theme(ui::Theme::for_id(id));
        let [dark, light] = [0x000000ff, 0xffffffff].map(|wallpaper| {
            let backdrop = theme
                .wallpaper_veil()
                .map_or(wallpaper, |(veil, _)| composite_opaque(wallpaper, veil));
            let base = composite_opaque(backdrop, workspace_scrim(theme));
            composite_opaque(base, workspace_panel(theme.panel))
        });
        assert_ne!(dark, light, "{id:?} 常驻面板不应完全遮挡壁纸");
        assert_eq!(
            composite_opaque(dark, theme.panel_high),
            composite_opaque(light, theme.panel_high),
            "{id:?} 输入卡片不应透出壁纸"
        );
    }
}

/// 场景：验证幕僚表面色动态映射 `ThemeId::ALL` 全部 6 套深色主题，不再回退硬编码单色板。
/// 数据构造：遍历 `ThemeId::ALL`（InkBlack/Graphite/WarmObsidian/SapphireNight/Moonstone/DeepPetrol）。
/// 执行过程：逐一调用 `derive_staff_theme` 与 `map_node_palette` 检查不透明表面阶梯与语义色区分度。
/// 预期结果：6 套深色主题底色互不相同、全不透明（alpha=0xff），各节点状态色组互相区分。
#[test]
fn staff_theme_adapts_to_all_six_dark_themes_with_distinct_surfaces() {
    let mut graphites = HashSet::new();
    let mut panels = HashSet::new();
    for id in ThemeId::ALL {
        assert!(id.is_dark(), "现行目录应仅含深色主题：{id:?}");
        let derived = derive_staff_theme(ui::Theme::for_id(id));
        assert_eq!(
            derived.graphite & 0xff,
            0xff,
            "主题 {id:?} 的幕僚背景底色必须完全不透明"
        );
        assert_eq!(
            derived.panel & 0xff,
            0xff,
            "主题 {id:?} 的幕僚主表面必须完全不透明"
        );
        assert_eq!(
            derived.panel_high & 0xff,
            0xff,
            "主题 {id:?} 的幕僚高表面必须完全不透明"
        );
        assert_ne!(
            derived.graphite, derived.panel,
            "主题 {id:?} 的底色与卡片面板必须存在层次区分"
        );
        assert_ne!(
            derived.panel, derived.panel_high,
            "主题 {id:?} 的主表面与抬升表面必须存在层次区分"
        );
        graphites.insert(derived.graphite);
        panels.insert(derived.panel);

        let done = map_node_palette(derived, MapNodeCategory::Execution, NodeStatus::Done, None);
        let running = map_node_palette(
            derived,
            MapNodeCategory::Execution,
            NodeStatus::Running,
            None,
        );
        let review = map_node_palette(
            derived,
            MapNodeCategory::Execution,
            NodeStatus::Running,
            Some(NodeWorkerState::FinishedPendingReview),
        );
        let hitl = map_node_palette(
            derived,
            MapNodeCategory::Grilling,
            NodeStatus::WaitingHitl,
            None,
        );
        let failed = map_node_palette(
            derived,
            MapNodeCategory::Execution,
            NodeStatus::Failed,
            None,
        );
        let fog = map_node_palette(derived, MapNodeCategory::Fog, NodeStatus::Ready, None);
        let dest = map_node_palette(
            derived,
            MapNodeCategory::Destination,
            NodeStatus::Pending,
            None,
        );
        assert_ne!(
            done.bar, running.bar,
            "{id:?}: Done 与 Running 色条必须区分"
        );
        assert_ne!(
            running.bar, review.bar,
            "{id:?}: Running 与待验收色条必须区分"
        );
        assert_ne!(
            hitl.bar, failed.bar,
            "{id:?}: WaitingHitl 与 Failed 色条必须区分"
        );
        assert_ne!(fog.bar, dest.bar, "{id:?}: Fog 与 Destination 色条必须区分");
        assert_eq!(
            done.fill & 0xff,
            0xff,
            "{id:?}: 实体节点填充必须不透明不透线"
        );
        assert_eq!(
            fog.fill & 0xff,
            0xff,
            "{id:?}: 迷雾节点填充必须不透明不透线"
        );
    }
    assert_eq!(
        graphites.len(),
        ThemeId::ALL.len(),
        "6 套深色主题的幕僚底色不得硬编码为同一颜色"
    );
    assert_eq!(
        panels.len(),
        ThemeId::ALL.len(),
        "6 套深色主题的幕僚面板色不得硬编码为同一颜色"
    );
}
