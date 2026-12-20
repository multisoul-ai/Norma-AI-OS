//! 画布布局策略的应用入口：显式重排全部卡片，或只为刚创建的卡片写入目标格。

use super::MultisoulApp;
use crate::canvas::layout_strategy::{
    apply_embedded_project_reflow_for_area, apply_new_workspace_node_layout_for_area,
    apply_workspace_reflow_for_area, workspace_bounds_for_index,
};
use crate::canvas::master_layout::{reapply_master_layout_for_area, term_grid_size_for_card};
use canvas::{CanvasRect, NodeId, NodeType, SplitDirection, Vec2};
use gpui::Window;

impl MultisoulApp {
    pub(super) fn split_target(&self) -> Option<NodeId> {
        let visible = |node: &canvas::CanvasNode| {
            crate::canvas::visibility::embedded_node_visible(
                node.kind.node_type(),
                self.desktop_host.is_some(),
            )
        };
        if let Some(id) = super::keyboard::current_focused_or_single_selected_node_id(&self.runtime)
        {
            return self
                .runtime
                .document
                .node(id)
                .filter(|node| visible(node))
                .map(|node| node.id);
        }
        let mut nodes = self
            .runtime
            .document
            .nodes()
            .iter()
            .filter(|node| visible(node));
        let first = nodes.next()?;
        nodes.next().is_none().then_some(first.id)
    }

    pub(crate) fn split_bounds(&self, id: NodeId, direction: SplitDirection) -> Option<CanvasRect> {
        let document = &self.runtime.document;
        let zoom = document.viewport.zoom.max(0.001);
        let gap = self.layout_gap_canvas();
        let bounds = if let Some(size) = self.desktop_embedded_canvas_size {
            let ids: Vec<_> = document
                .nodes()
                .iter()
                .filter(|node| {
                    crate::canvas::visibility::embedded_node_visible(node.kind.node_type(), true)
                })
                .map(|node| node.id)
                .collect();
            let area = CanvasRect {
                origin: document.viewport.screen_to_canvas(Vec2::ZERO),
                size: Vec2::new(size.x / zoom, size.y / zoom),
            };
            let mut config = self
                .effective_layout_strategy(area, zoom)
                .grid_config_for_zoom(zoom);
            config.gap_canvas = gap;
            document
                .layout
                .pane_assignments(&ids, area, config)
                .into_iter()
                .find(|slot| slot.node_id == id)?
                .bounds
        } else {
            self.presented_node_bounds(id)?
        };
        let next = direction.divide(bounds, gap).1;
        crate::cards::term::card::fits_terminal(next, zoom).then_some(next)
    }

    pub(crate) fn visible_card_count(&self) -> usize {
        self.runtime
            .document
            .nodes()
            .iter()
            .filter(|node| {
                crate::canvas::visibility::embedded_node_visible(
                    node.kind.node_type(),
                    self.desktop_host.is_some(),
                )
            })
            .count()
    }

    pub(crate) fn split_availability(&self, target: Option<NodeId>) -> runtime::SplitAvailability {
        let Some(id) = target else {
            return runtime::SplitAvailability {
                can_right: false,
                can_down: false,
            };
        };
        runtime::SplitAvailability {
            can_right: self.split_bounds(id, SplitDirection::Right).is_some(),
            can_down: self.split_bounds(id, SplitDirection::Down).is_some(),
        }
    }

    pub(crate) fn split_preview_canvas_rect(
        &self,
        mode: runtime::PendingSplitMode,
        area: CanvasRect,
        zoom: f32,
    ) -> Option<CanvasRect> {
        match mode {
            runtime::PendingSplitMode::Split {
                target, direction, ..
            } => {
                let gap = self.layout_gap_canvas();
                let document = &self.runtime.document;
                let ids: Vec<_> = document
                    .nodes()
                    .iter()
                    .filter(|node| {
                        crate::canvas::visibility::embedded_node_visible(
                            node.kind.node_type(),
                            self.desktop_host.is_some(),
                        )
                    })
                    .map(|node| node.id)
                    .collect();
                let mut config = self
                    .effective_layout_strategy(area, zoom)
                    .grid_config_for_zoom(zoom);
                config.gap_canvas = gap;
                let bounds = document
                    .layout
                    .pane_assignments(&ids, area, config)
                    .into_iter()
                    .find(|slot| slot.node_id == target)
                    .map(|slot| slot.bounds)
                    .or_else(|| self.presented_node_bounds(target))
                    .or_else(|| document.node(target).map(|node| node.bounds))?;
                Some(direction.divide(bounds, gap).1)
            }
            runtime::PendingSplitMode::FirstCard => Some(workspace_bounds_for_index(
                0,
                area,
                zoom,
                self.effective_layout_strategy(area, zoom),
            )),
        }
    }

    pub(crate) fn create_terminal(
        &mut self,
        split: Option<(NodeId, SplitDirection)>,
        window: &mut Window,
    ) -> bool {
        let zoom = self.runtime.document.viewport.zoom;
        let bounds = if let Some((id, direction)) = split {
            let Some(bounds) = self.split_bounds(id, direction) else {
                return false;
            };
            bounds
        } else {
            self.next_tiled_node_bounds(window)
        };
        let (cols, rows) = term_grid_size_for_card(NodeType::Term, bounds, zoom);
        let node_id = match self.runtime.spawn_terminal(bounds, "/bin/zsh", cols, rows) {
            Ok(node_id) => node_id,
            Err(error) => {
                tracing::error!(%error, "failed to spawn terminal");
                self.workspace_state.error = Some(ui::i18n::LocalizedText::new(
                    "chrome.could_not_create_the_card_check_the_runtime_environment_and_try",
                ));
                return false;
            }
        };
        tracing::info!(?node_id, "spawned terminal node");
        crate::telemetry::terminal_created();
        if let Some((target, direction)) = split {
            self.master_layout.clear();
            self.runtime
                .document
                .layout
                .split(target, node_id, direction);
        }
        crate::canvas::spawn_focus::activate_spawned_node(&mut self.runtime, node_id);
        self.motion.spawn_node(node_id, bounds);
        self.motion.start_initialization(
            node_id,
            crate::motion::InitializationAnimationKind::Terminal,
        );
        self.apply_layout_for_new_node(node_id, window);
        self.mark_canvas_dirty();
        self.mark_session_dirty();
        true
    }

    fn stable_embedded_layout_area(&self, current: CanvasRect) -> CanvasRect {
        let Some(size) = self.desktop_embedded_reflow_size else {
            return current;
        };
        let viewport = self.runtime.document.viewport;
        let top_left = self
            .desktop_embedded_layout_origin
            .unwrap_or_else(|| viewport.screen_to_canvas(Vec2::ZERO));
        // A small App window must not persist its temporary single-column presentation.
        // Keep enough project space for the default three-column layout; drawers and window
        // width still determine the visible presentation in embedded_canvas.rs.
        let stable_size = Vec2::new(size.x.max(945.0), size.y.max(645.0));
        CanvasRect::new(
            top_left.x,
            top_left.y,
            stable_size.x / viewport.zoom.max(0.001),
            stable_size.y / viewport.zoom.max(0.001),
        )
    }

    fn effective_layout_strategy(
        &self,
        area: CanvasRect,
        zoom: f32,
    ) -> crate::canvas::layout_strategy::CanvasLayoutStrategy {
        if self.desktop_host.is_some() {
            crate::canvas::layout_strategy::embedded_project_layout_strategy(
                self.layout_strategy,
                area.size.x * zoom,
            )
        } else {
            self.layout_strategy
        }
    }

    pub(crate) fn layout_gap_canvas(&self) -> f32 {
        self.runtime
            .document
            .layout
            .gap_canvas(self.runtime.document.viewport.zoom)
    }

    fn apply_tiled_nodes(&mut self, window: &mut Window) {
        let area = self.visible_canvas_rect(window);
        let zoom = self.runtime.document.viewport.zoom;
        let layout_area = if self.desktop_host.is_some() {
            self.stable_embedded_layout_area(area)
        } else {
            area
        };
        let strategy = self.effective_layout_strategy(layout_area, zoom);
        if self.desktop_host.is_some() {
            apply_embedded_project_reflow_for_area(
                &mut self.runtime,
                &mut self.motion,
                layout_area,
                zoom,
                strategy,
            );
            self.refresh_desktop_presentation_for_area(area, zoom);
        } else {
            apply_workspace_reflow_for_area(
                &mut self.runtime,
                &mut self.motion,
                area,
                zoom,
                strategy,
            );
        }
    }

    pub(crate) fn next_tiled_node_bounds(&self, window: &mut Window) -> CanvasRect {
        self.next_tiled_node_bounds_for_area(
            self.visible_canvas_rect(window),
            self.runtime.document.viewport.zoom,
        )
    }

    pub(crate) fn next_tiled_node_bounds_for_area(
        &self,
        area: CanvasRect,
        zoom: f32,
    ) -> CanvasRect {
        let layout_area = if self.desktop_host.is_some() {
            self.stable_embedded_layout_area(area)
        } else {
            area
        };
        let node_count = self
            .runtime
            .document
            .nodes()
            .iter()
            .filter(|node| {
                self.desktop_host.is_none()
                    || crate::canvas::visibility::embedded_node_visible(node.kind.node_type(), true)
            })
            .count();
        workspace_bounds_for_index(
            node_count,
            layout_area,
            zoom,
            self.effective_layout_strategy(layout_area, zoom),
        )
    }

    pub(crate) fn reflow_tiled_nodes(&mut self, window: &mut Window) {
        self.runtime.document.layout.clear_splits();
        self.master_layout.clear();
        self.apply_tiled_nodes(window);
    }

    /// After a successful card-order swap, re-apply the active layout so grid slots exchange.
    /// Desktop embedded projects must reflow saved bounds; presentation-only refresh is not enough.
    pub(crate) fn finish_card_swap(&mut self, window: &mut Window) {
        self.apply_layout_for_current_mode(window);
    }

    pub(crate) fn apply_layout_for_new_node(&mut self, node_id: NodeId, window: &mut Window) {
        let area = self.visible_canvas_rect(window);
        let zoom = self.runtime.document.viewport.zoom;
        self.apply_layout_for_new_node_for_area(node_id, area, zoom);
    }

    pub(crate) fn apply_layout_for_new_node_for_area(
        &mut self,
        node_id: NodeId,
        area: CanvasRect,
        zoom: f32,
    ) {
        if self.desktop_host.is_some() {
            self.master_layout.clear();
            let layout_area = self.stable_embedded_layout_area(area);
            let strategy = self.effective_layout_strategy(layout_area, zoom);
            apply_embedded_project_reflow_for_area(
                &mut self.runtime,
                &mut self.motion,
                layout_area,
                zoom,
                strategy,
            );
            self.refresh_desktop_presentation_for_area(area, zoom);
            return;
        }
        let strategy = self.effective_layout_strategy(area, zoom);
        if self.master_layout.is_active()
            && reapply_master_layout_for_area(
                &mut self.master_layout,
                &mut self.runtime,
                &mut self.motion,
                area,
                zoom,
            )
        {
            return;
        }
        apply_new_workspace_node_layout_for_area(
            &mut self.runtime,
            &mut self.motion,
            node_id,
            area,
            zoom,
            strategy,
        );
    }

    pub(crate) fn apply_layout_for_current_mode(&mut self, window: &mut Window) {
        let area = self.visible_canvas_rect(window);
        let zoom = self.runtime.document.viewport.zoom;
        if self.master_layout.is_active() {
            // Match tiled desktop: persist against the stable window area, then adapt
            // the drawer-sized presentation overlay. Never write the narrow drawer canvas
            // into saved master/detail coordinates.
            let layout_area = if self.desktop_host.is_some() {
                self.stable_embedded_layout_area(area)
            } else {
                area
            };
            let reapplied = reapply_master_layout_for_area(
                &mut self.master_layout,
                &mut self.runtime,
                &mut self.motion,
                layout_area,
                zoom,
            );
            if reapplied {
                if self.desktop_host.is_some() {
                    self.refresh_desktop_presentation_for_area(area, zoom);
                }
                return;
            }
        }
        self.master_layout.clear();
        self.apply_tiled_nodes(window);
    }
}
