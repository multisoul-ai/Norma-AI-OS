//! Terminal card renderer.

use crate::canvas::terminal_path_cache::TerminalPathScope;
use crate::cards::chrome::{CardChrome, TITLE_BAR_H};
use crate::cards::term::view::{
    render_terminal_node, terminal_content_mode, TerminalNodeRenderOptions, TERM_CELL_PX,
    TERM_LINE_PX, TERM_PADDING_PX,
};
use crate::cards::{Card, CardBodyContext};
use canvas::{CanvasNode, CanvasRect, NodeType};
use gpui::AnyElement;
use runtime::{NodeResize, Runtime};

const MIN_TERMINAL_COLS: u16 = 20;
const MIN_TERMINAL_ROWS: u16 = 3;

pub struct TermCard;

pub static CARD: TermCard = TermCard;

impl Card for TermCard {
    fn ty(&self) -> NodeType {
        NodeType::Term
    }

    fn chrome(&self, _node: &CanvasNode, _runtime: &Runtime) -> CardChrome {
        CardChrome {
            title: ui::i18n::text("cards.terminal").to_string(),
            title_detail: None,
            refreshable: false,
            task_badge: None,
        }
    }

    fn body(&self, node: &CanvasNode, context: CardBodyContext<'_>) -> AnyElement {
        let content_mode = terminal_content_mode(context.initialization);
        let selection = context
            .text_selection
            .filter(|selection| selection.node_id == node.id && !selection.is_empty())
            .map(|selection| selection.range());
        let view = content_mode
            .requires_live_view()
            .then(|| context.runtime.node_view(node.id))
            .flatten();
        render_terminal_node(
            view,
            TerminalNodeRenderOptions {
                node_id: node.id,
                terminal_render_cache: context.terminal_render_cache,
                theme: context.theme,
                zoom: context.zoom,
                bottom_radius_px: context.bottom_radius_px,
                selection,
                focused: context.focused,
                reduce_motion: context.reduce_motion,
                initialization: context.initialization,
                cursor_phase: context.terminal_cursor_phase,
                path_scope: TerminalPathScope::for_node(
                    &context.terminal_path_cache,
                    context.runtime,
                    node.id,
                ),
            },
        )
    }

    fn resize(&self, bounds: CanvasRect, zoom: f32) -> Option<NodeResize> {
        Some(term_resize(bounds, zoom))
    }

    fn wheel_scroll_mode(&self) -> crate::cards::CardWheelScrollMode {
        crate::cards::CardWheelScrollMode::TerminalScrollback
    }
}

fn grid_capacity(bounds: CanvasRect, zoom: f32) -> (f32, f32) {
    let zoom = zoom.max(0.001);
    let screen_w = (bounds.size.x * zoom).max(0.0);
    let screen_h = (bounds.size.y * zoom).max(0.0);
    let content_w = (screen_w - TERM_PADDING_PX * 2.0).max(0.0);
    let content_h = (screen_h - TITLE_BAR_H * zoom - TERM_PADDING_PX * 2.0).max(0.0);
    (
        content_w / (TERM_CELL_PX * zoom),
        content_h / (TERM_LINE_PX * zoom),
    )
}

pub(crate) fn fits_terminal(bounds: CanvasRect, zoom: f32) -> bool {
    let (cols, rows) = grid_capacity(bounds, zoom);
    cols >= f32::from(MIN_TERMINAL_COLS) && rows >= f32::from(MIN_TERMINAL_ROWS)
}

pub(crate) fn term_resize(bounds: CanvasRect, zoom: f32) -> NodeResize {
    let (cols, rows) = grid_capacity(bounds, zoom);
    let cols = clamp_terminal_dimension(cols, MIN_TERMINAL_COLS);
    let rows = clamp_terminal_dimension(rows, MIN_TERMINAL_ROWS);
    NodeResize::TermGrid { cols, rows }
}

fn clamp_terminal_dimension(raw: f32, min: u16) -> u16 {
    raw.floor().clamp(f32::from(min), f32::from(u16::MAX)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TermCard resize 将卡片 bounds 换算为 terminal grid 尺寸。
    ///
    /// 数据构造（含关键数值推导）：
    ///   bounds = size(800x426)，zoom=1
    ///   padding = 8px * 2 = 16px
    ///   title bar = 32px
    ///   content_w = 800 - 16 = 784；TERM_CELL_PX=8 → cols=floor(784/8)=98
    ///   content_h = 426 - 32 - 16 = 378；TERM_LINE_PX=16 → rows=floor(378/16)=23
    ///
    /// 执行过程：
    ///   1. term_resize(bounds, 1.0)
    ///   2. 拆出 NodeResize::TermGrid
    ///
    /// 预期结果：
    ///   - 正断言：cols=98, rows=22
    ///   - 负断言：cols 不应退回最小值 20，rows 不应退回最小值 3
    #[test]
    fn test_term_resize_converts_card_bounds_to_grid_dimensions() {
        let resize = term_resize(CanvasRect::new(0.0, 0.0, 800.0, 426.0), 1.0);
        let NodeResize::TermGrid { cols, rows } = resize;

        assert_eq!(cols, 98, "800px 宽卡片应换算为 98 列");
        assert_eq!(rows, 23, "426px 高卡片应在 32px 标题栏下换算为 23 行");
        assert_ne!(cols, 20, "宽度充足时 cols 不应退回最小值 20");
        assert_ne!(rows, 3, "高度充足时 rows 不应退回最小值 3");
    }

    /// TermCard chrome 不显示 Agent task badge。
    ///
    /// 数据构造（含关键数值推导）：
    ///   Terminal node: id=1, bounds=100x80
    ///   runtime 为空；Terminal card 不读取 Agent task state
    ///
    /// 执行过程：
    ///   1. 构造 Terminal CanvasNode
    ///   2. 调用 TermCard.chrome
    ///
    /// 预期结果：
    ///   - 正断言：title 为 Terminal
    ///   - 负断言：task_badge 必须为 None
    #[test]
    fn test_term_card_chrome_has_no_task_badge() {
        let runtime = Runtime::new();
        let node = CanvasNode {
            id: 1,
            kind: canvas::CanvasNodeKind::Term(canvas::TermSpec),
            bounds: CanvasRect::new(0.0, 0.0, 100.0, 80.0),
            z_index: 1,
            selected: false,
        };

        let chrome = CARD.chrome(&node, &runtime);

        assert_eq!(
            chrome.title, "Terminal",
            "Terminal card 标题应保持 Terminal"
        );
        assert!(
            chrome.task_badge.is_none(),
            "Terminal card 不应显示 Agent task badge"
        );
    }
}
