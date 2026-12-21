//! 全局雷达统计收集、58px GPUI `canvas` 环形进度绘制与 KPI 卡片。

use super::*;
use gpui::{canvas, div, point, prelude::*, px, rgba, Div, PathBuilder, Window};
use norma::protocol::{MapWorkerStatus, NodeStatus, NodeWorkerState};
use runtime::island::bloub::Mood;
use runtime::AgentTaskState;
use ui::component::StyledExt;
use ui::i18n::text as t;

pub(super) struct ActiveWorkerCard {
    pub area_id: String,
    pub project_name: String,
    pub card_id: Option<u64>,
    pub map_ref: Option<(String, String)>,
    pub name: String,
    pub step_hint: String,
    pub staff_owned: bool,
    pub activity: RadarActivity,
}

#[derive(Clone, Copy)]
pub(super) enum RadarActivity {
    Map(MapWorkerStatus),
    Running,
    WaitingHitl,
    PendingReview,
}

impl RadarActivity {
    pub fn is_running(self) -> bool {
        matches!(self, Self::Running | Self::Map(MapWorkerStatus::Running))
    }

    pub fn appearance(self, theme: &ui::Theme) -> (&'static str, u32, Mood) {
        match self {
            Self::Map(status) => {
                let (label, color) = super::map_worker_bar::map_worker_badge(status, theme);
                let mood = match status {
                    MapWorkerStatus::Running => Mood::Working,
                    MapWorkerStatus::Failed => Mood::Failed,
                    MapWorkerStatus::Completed => Mood::Responded,
                    MapWorkerStatus::Idle => Mood::Idle,
                    MapWorkerStatus::WaitingPermission
                    | MapWorkerStatus::WaitingQuestion
                    | MapWorkerStatus::PausedHitl => Mood::Waiting,
                };
                (label, color, mood)
            }
            Self::Running => ("staff.map.status_running", theme.accent_cyan, Mood::Working),
            Self::WaitingHitl => (
                "staff.map.status_waiting_hitl",
                theme.accent_warm,
                Mood::Waiting,
            ),
            Self::PendingReview => (
                "staff.map.status_pending_review",
                theme.accent_violet,
                Mood::Responded,
            ),
        }
    }
}

impl MultisoulApp {
    pub(super) fn render_progress_ring(&self, pct: usize, arc_color: u32, track_color: u32) -> Div {
        let theme = self.staff_theme();
        let frac = (pct as f32 / 100.0).clamp(0.0, 1.0);
        div()
            .relative()
            .size(px(58.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                        let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                        let r = 23.0_f32;
                        paint_ring_arc(window, cx, cy, r, 1.0, track_color);
                        if frac > 0.0 {
                            paint_ring_arc(window, cx, cy, r, frac, arc_color);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .font_bold()
                    .text_color(rgba(theme.text_primary))
                    .child(format!("{pct}%")),
            )
    }

    pub(super) fn radar_kpi_card(&self, label: &'static str, value: usize, color: u32) -> Div {
        let theme = self.staff_theme();
        div()
            .p(px(10.))
            .rounded(px(12.))
            .bg(rgba(theme.panel))
            .border_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.text_secondary))
                    .child(label),
            )
            .child(
                div()
                    .text_size(px(18.))
                    .font_bold()
                    .text_color(rgba(color))
                    .child(value.to_string()),
            )
    }

    pub(super) fn collect_workspace_active_workers(&self, cx: &gpui::App) -> Vec<ActiveWorkerCard> {
        let Some(ws_id) = self.desktop_workspace.active_id.as_deref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut seen_cards = std::collections::HashSet::new();
        for area in self
            .desktop_workspace
            .areas
            .iter()
            .filter(|a| a.desktop_workspace_id == ws_id)
        {
            let Some(entity) = self
                .desktop_workspace
                .sessions
                .get(&(ws_id.to_owned(), area.id.clone()))
            else {
                continue;
            };
            let project = entity.read(cx);
            for node in project.runtime.document.nodes() {
                let Some(state) = project.runtime.agent_task_state(node.id) else {
                    continue;
                };
                if !matches!(
                    state,
                    AgentTaskState::Thinking
                        | AgentTaskState::RunningTool { .. }
                        | AgentTaskState::WaitingApproval { .. }
                        | AgentTaskState::WaitingQuestion
                ) {
                    continue;
                }
                let staff_owned = project.runtime.staff_dispatch_id(node.id).is_some();
                seen_cards.insert((area.id.clone(), node.id));
                out.push(ActiveWorkerCard {
                    area_id: area.id.clone(),
                    project_name: area.display_name.clone(),
                    card_id: Some(node.id),
                    map_ref: None,
                    name: node.kind.display_title(),
                    step_hint: String::new(),
                    staff_owned,
                    activity: if matches!(
                        state,
                        AgentTaskState::WaitingQuestion | AgentTaskState::WaitingApproval { .. }
                    ) {
                        RadarActivity::WaitingHitl
                    } else {
                        RadarActivity::Running
                    },
                });
            }
        }
        let projects = self.workspace_projects_summary(cx);
        let mut seen_maps = std::collections::HashSet::new();
        for run in self.staff.ws.map_worker_runs.values() {
            if run.status == MapWorkerStatus::Idle
                || self.staff.ws.is_map_wish_archived(&run.map_id)
            {
                continue;
            }
            let Some(map) = self.staff.ws.maps.get(&run.map_id) else {
                continue;
            };
            seen_maps.insert(map.id.clone());
            let area_id = map.area_id.clone().unwrap_or_default();
            let project_name = projects
                .iter()
                .find(|p| p.area_id == area_id)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| t("staff.wishes.multi_project").to_owned());
            let engine_label = brain::BackendKind::from_slug(&run.backend)
                .map(|k| k.label().to_owned())
                .unwrap_or_else(|| run.backend.clone());
            let focus_node = run
                .active_focus_node_id
                .clone()
                .unwrap_or_else(|| map.destination_id.clone());
            out.push(ActiveWorkerCard {
                area_id,
                project_name,
                card_id: None,
                map_ref: Some((map.id.clone(), focus_node)),
                name: engine_label,
                step_hint: map.destination_summary.clone(),
                staff_owned: true,
                activity: RadarActivity::Map(run.status),
            });
        }
        for map in self.staff.ws.maps.values() {
            if seen_maps.contains(&map.id) {
                continue;
            }
            for node in &map.nodes {
                if !matches!(node.status, NodeStatus::Running | NodeStatus::WaitingHitl) {
                    continue;
                }
                if let Some(cref) = node.card_ref.as_ref() {
                    if seen_cards.contains(cref) {
                        continue;
                    }
                }
                let area_id = node.area_id.clone().unwrap_or_default();
                let project_name = projects
                    .iter()
                    .find(|p| p.area_id == area_id)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| t("staff.wishes.multi_project").to_owned());
                out.push(ActiveWorkerCard {
                    area_id,
                    project_name,
                    card_id: node.card_ref.as_ref().map(|(_, id)| *id),
                    map_ref: Some((map.id.clone(), node.id.clone())),
                    name: node
                        .dispatch_id
                        .clone()
                        .unwrap_or_else(|| t("staff.radar.hitl_owner").to_owned()),
                    step_hint: node.title.clone(),
                    staff_owned: true,
                    activity: if node.status == NodeStatus::WaitingHitl {
                        RadarActivity::WaitingHitl
                    } else if node.worker_state == Some(NodeWorkerState::FinishedPendingReview) {
                        RadarActivity::PendingReview
                    } else {
                        RadarActivity::Running
                    },
                });
            }
        }
        out.sort_by_key(|w| (!w.staff_owned, w.area_id.clone(), w.card_id));
        out
    }
}

fn paint_ring_arc(window: &mut Window, cx: f32, cy: f32, radius: f32, fraction: f32, color: u32) {
    let steps = ((fraction * 48.0).ceil() as usize).max(2);
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = fraction * std::f32::consts::TAU;
    let mut path = PathBuilder::stroke(px(5.0));
    for i in 0..=steps {
        let angle = start + sweep * (i as f32 / steps as f32);
        let p = point(px(cx + radius * angle.cos()), px(cy + radius * angle.sin()));
        if i == 0 {
            path.move_to(p);
        } else {
            path.line_to(p);
        }
    }
    if let Ok(built) = path.build() {
        window.paint_path(built, rgba(color));
    }
}
