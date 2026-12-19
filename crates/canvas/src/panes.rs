use crate::{
    compute_configurable_grid_layout, CanvasRect, ConfigurableGridConfig, GridCardSizing,
    LayoutAssignment, NodeId,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum SplitDirection {
    Right,
    Down,
}

impl SplitDirection {
    pub fn divide(self, mut bounds: CanvasRect, gap: f32) -> (CanvasRect, CanvasRect) {
        let mut next = bounds;
        let (size, other, offset) = match self {
            Self::Right => (&mut bounds.size.x, &mut next.size.x, &mut next.origin.x),
            Self::Down => (&mut bounds.size.y, &mut next.size.y, &mut next.origin.y),
        };
        let gap = gap.clamp(0.0, *size / 2.0);
        *size = (*size - gap) / 2.0;
        *other = *size;
        *offset += *size + gap;
        (bounds, next)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Split {
    target: NodeId,
    child: NodeId,
    direction: SplitDirection,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct CardLayout {
    gap_px: Option<u8>,
    splits: Vec<Split>,
}

impl CardLayout {
    pub const MAX_GAP: u8 = 48;

    pub fn gap_px(&self) -> u8 {
        self.gap_px.unwrap_or(24).min(Self::MAX_GAP)
    }

    pub fn set_gap_px(&mut self, gap: u8) {
        self.gap_px = Some(gap.min(Self::MAX_GAP));
    }

    pub fn gap_canvas(&self, zoom: f32) -> f32 {
        f32::from(self.gap_px()) / zoom.max(0.001)
    }

    pub fn stack_gap_canvas(&self, zoom: f32) -> f32 {
        self.gap_px
            .map_or(12.0 / zoom.max(0.001), |_| self.gap_canvas(zoom))
    }

    pub fn split(&mut self, target: NodeId, child: NodeId, direction: SplitDirection) {
        self.splits.push(Split {
            target,
            child,
            direction,
        });
    }

    pub fn has_splits(&self) -> bool {
        !self.splits.is_empty()
    }

    pub fn clear_splits(&mut self) {
        self.splits.clear();
    }

    pub(crate) fn swap(&mut self, first: NodeId, second: NodeId) {
        for split in &mut self.splits {
            for id in [&mut split.target, &mut split.child] {
                if *id == first {
                    *id = second;
                } else if *id == second {
                    *id = first;
                }
            }
        }
    }

    pub(crate) fn remove(&mut self, id: NodeId) -> Option<NodeId> {
        let index = self
            .splits
            .iter()
            .rposition(|split| split.target == id || split.child == id)?;
        let split = self.splits.remove(index);
        if split.target == id {
            self.swap(id, split.child);
            Some(split.child)
        } else {
            None
        }
    }

    pub fn assignments(
        &self,
        ids: &[NodeId],
        area: CanvasRect,
        config: ConfigurableGridConfig,
    ) -> Vec<LayoutAssignment> {
        if self.splits.is_empty() {
            return compute_configurable_grid_layout(ids, area, config);
        }
        self.pane_assignments(ids, area, config)
    }

    pub fn pane_assignments(
        &self,
        ids: &[NodeId],
        area: CanvasRect,
        mut config: ConfigurableGridConfig,
    ) -> Vec<LayoutAssignment> {
        let roots: Vec<_> = ids
            .iter()
            .copied()
            .filter(|id| !self.splits.iter().any(|split| split.child == *id))
            .collect();
        config.track_count = config.track_count.min(roots.len());
        config.sizing = GridCardSizing::FitViewport;
        let mut slots = compute_configurable_grid_layout(&roots, area, config);
        let mut indices: HashMap<_, _> = slots
            .iter()
            .enumerate()
            .map(|(index, slot)| (slot.node_id, index))
            .collect();
        for split in &self.splits {
            let Some(&index) = indices.get(&split.target) else {
                continue;
            };
            if !ids.contains(&split.child) || indices.contains_key(&split.child) {
                continue;
            }
            let (first, second) = split
                .direction
                .divide(slots[index].bounds, config.gap_canvas);
            slots[index].bounds = first;
            indices.insert(split.child, slots.len());
            slots.push(LayoutAssignment {
                node_id: split.child,
                bounds: second,
            });
        }
        if slots.len() != ids.len() {
            return compute_configurable_grid_layout(ids, area, config);
        }
        slots
    }
}
