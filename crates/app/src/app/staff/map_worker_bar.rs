//! 推进图顶部唯一 ACP Worker 状态条、切换引擎菜单与可展开实时执行流/补充指令抽屉。

use super::*;
use crate::app::brain_host::{map_worker_runtime, BackendCatalog};
use brain::backend::BackendKind;
use brain::model_config::claude_fallback_catalog;
use gpui::{div, prelude::*, px, rgba, Div, Entity, Stateful, Window};
use norma::protocol::{KnowledgeMap, MapWorkerStatus};
use ui::component::{
    button::{Button, ButtonVariants},
    input::{InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    Sizable, StyledExt,
};
use ui::i18n::{format as tf, text as t};
use ui::icons::with_alpha;

pub(super) type MapWorkerModelOption = (String, String, Vec<(String, String)>);

pub(super) fn map_worker_badge(status: MapWorkerStatus, theme: &ui::Theme) -> (&'static str, u32) {
    match status {
        MapWorkerStatus::Idle => ("staff.map_worker.status_idle", theme.text_tertiary),
        MapWorkerStatus::Running => ("staff.map_worker.status_running", theme.accent_cyan),
        MapWorkerStatus::WaitingPermission => (
            "staff.map_worker.status_waiting_permission",
            theme.accent_warm,
        ),
        MapWorkerStatus::WaitingQuestion => (
            "staff.map_worker.status_waiting_question",
            theme.accent_warm,
        ),
        MapWorkerStatus::PausedHitl => ("staff.map_worker.status_paused", theme.accent_warm),
        MapWorkerStatus::Failed => ("staff.map_worker.status_failed", theme.destructive),
        MapWorkerStatus::Completed => ("staff.map_worker.status_completed", theme.success),
    }
}

pub(super) fn map_mode(
    map: &KnowledgeMap,
    run: Option<&norma::protocol::MapWorkerRun>,
    theme: &ui::Theme,
) -> (&'static str, u32) {
    use norma::protocol::{HostControl, HostStage};
    if let Some(host) = &map.host_schedule {
        match host.control {
            HostControl::Accepted => return map_worker_badge(MapWorkerStatus::Completed, theme),
            HostControl::AwaitingAcceptance => {
                return ("staff.map_worker.pause_review", theme.accent_warm)
            }
            HostControl::Cancelled => return ("staff.map_worker.cancelled", theme.text_secondary),
            _ => {}
        }
        if host
            .attempt
            .as_ref()
            .is_some_and(|a| a.stage == HostStage::Review)
        {
            return ("staff.map_worker.checking", theme.accent_warm);
        }
    }
    if !map.execution_approved {
        return ("staff.map.mode_awaiting_approval", theme.accent_warm);
    }
    if let Some(r) = run.filter(|r| r.status != MapWorkerStatus::Running) {
        return map_worker_badge(r.status, theme);
    }
    ("staff.map.mode_auto_driving", theme.success)
}

impl MultisoulApp {
    // 仅投影到显示副本，不替 Worker 提交结果，也不污染重试时的业务状态。
    pub(super) fn display_worker_map(&self) -> Option<KnowledgeMap> {
        let mut map = self.staff.ws.focused_map()?.clone();
        if map.host_schedule.is_none() {
            let run = self.staff.ws.map_worker_runs.get(&map.id);
            for n in &mut map.nodes {
                if n.stale_worker_node(run) {
                    n.status = norma::protocol::NodeStatus::Failed;
                    n.worker_state = None;
                    n.failure_reason = Some("staff.map_worker.needs_check".into());
                }
            }
        }
        Some(map)
    }

    pub(super) fn ensure_map_worker_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.staff.ws.map_worker_input.is_some() {
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(ui::i18n::input_placeholder(
                    "staff.map_worker.input_placeholder",
                    window,
                    cx,
                ))
                .validate(|value, _| !value.contains(['\n', '\r']))
        });
        cx.subscribe_in(
            &input,
            window,
            |app, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    app.submit_map_worker_input(input, false, window, cx);
                }
            },
        )
        .detach();
        self.staff.ws.map_worker_input = Some(input);
    }

    pub(super) fn submit_map_worker_input(
        &mut self,
        input: &Entity<InputState>,
        interrupt: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(map_id) = self.staff.ws.focused_map().map(|m| m.id.clone()) else {
            return;
        };
        if let Err(err) = self.user_send_worker_instruction(map_id, text, interrupt, cx) {
            self.staff.error = Some(error_message(err));
        }
        input.update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    /// 供推进决策卡与顶部 Worker 状态条查询指定 ACP 后端的模型与思考强度选项。
    pub(super) fn map_worker_model_options_for(
        &self,
        kind: BackendKind,
    ) -> Vec<MapWorkerModelOption> {
        let fallback;
        let catalog = match self.brain_backend_catalog(kind) {
            Some(BackendCatalog::Ready(cat)) if !cat.models.is_empty() => cat,
            _ if kind == BackendKind::ClaudeCode => {
                fallback = claude_fallback_catalog();
                &fallback
            }
            _ => return Vec::new(),
        };
        catalog
            .models
            .iter()
            .map(|m| {
                let efforts = m
                    .efforts
                    .iter()
                    .map(|e| (e.id.clone(), e.name.clone()))
                    .collect();
                (m.id.clone(), m.name.clone(), efforts)
            })
            .collect()
    }

    /// 紧贴推进图 Hero 下方的唯一 ACP Worker 状态条 + 可展开实时执行流与补充对话抽屉。
    pub(super) fn render_map_worker_bar(
        &mut self,
        map: &KnowledgeMap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.ensure_map_worker_input(window, cx);
        let theme = self.staff_theme();
        let run = self.staff.ws.map_worker_runs.get(&map.id).cloned();
        let status = run
            .as_ref()
            .map(|r| r.status)
            .unwrap_or(MapWorkerStatus::Idle);
        let active = status.is_active();
        let host = map.host_schedule.as_ref();
        let reviewing = host.and_then(|s| s.attempt.as_ref()).is_some_and(|a| {
            a.stage == norma::protocol::HostStage::Review && a.review_id.is_some()
        });
        let locked = host.is_some_and(|s| {
            matches!(
                s.control,
                norma::protocol::HostControl::Cancelled
                    | norma::protocol::HostControl::Accepted
                    | norma::protocol::HostControl::AwaitingAcceptance
                    | norma::protocol::HostControl::Unapproved
            )
        });
        let (status_key, status_color) = if reviewing || locked {
            map_mode(map, run.as_ref(), &theme)
        } else {
            map_worker_badge(status, &theme)
        };
        let backend_slug = run
            .as_ref()
            .map(|r| r.backend.as_str())
            .or_else(|| map.worker_config.as_ref().map(|c| c.backend.as_str()))
            .or(map.default_agent.as_deref())
            .unwrap_or("claude");
        let backend_label = BackendKind::from_slug(backend_slug)
            .map(|k| k.label())
            .unwrap_or(backend_slug);
        let model_label = run
            .as_ref()
            .and_then(|r| r.model.as_deref())
            .or_else(|| map.worker_config.as_ref().and_then(|c| c.model.as_deref()));
        let effort_label = run
            .as_ref()
            .and_then(|r| r.effort.as_deref())
            .or_else(|| map.worker_config.as_ref().and_then(|c| c.effort.as_deref()));
        let mut engine_spec = backend_label.to_owned();
        if let Some(m) = model_label {
            engine_spec.push_str(&format!(" · {m}"));
        }
        if let Some(e) = effort_label {
            engine_spec.push_str(&format!(" · {e}"));
        }
        let queued = run.as_ref().map_or(0, |r| r.queued_messages);
        let drawer_open = self.staff.ws.map_worker_drawer_open;
        let map_id = map.id.clone();
        let avail = self
            .map_worker_backend_availability()
            .into_iter()
            .filter(|(kind, _)| host.is_none() || kind.slug() == "claude")
            .collect::<Vec<_>>();
        let app_weak = cx.weak_entity();
        let shared_repo = self
            .desktop_workspace
            .active_id
            .as_deref()
            .is_some_and(|ws| {
                let roots = self.map_project_roots(ws, map);
                map_worker_runtime::has_other_active_worker_sharing_repo(ws, &map.id, &roots)
            });

        let switch_map = map_id.clone();
        let cur_slug = backend_slug.to_owned();
        let engine_btn = Button::new("staff-map-worker-engine")
            .debug_selector(|| "staff-map-worker-engine".into())
            .custom(self.staff_neutral_style(cx))
            .xsmall()
            .h(px(23.))
            .px(px(8.))
            .rounded(px(6.))
            .label(t("staff.map_worker.btn_switch_engine"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (kind, installed) in &avail {
                    let slug = kind.slug().to_owned();
                    let label = if *installed {
                        kind.label().to_owned()
                    } else {
                        format!("{} ({})", kind.label(), t("staff.map_worker.not_installed"))
                    };
                    let app = app_weak.clone();
                    let mid = switch_map.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(cur_slug.eq_ignore_ascii_case(&slug))
                            .disabled(!*installed)
                            .on_click(move |_, _, cx| {
                                let mid = mid.clone();
                                let slug = slug.clone();
                                let _ = app.update(cx, |app, cx| {
                                    if let Err(err) = app.start_or_resume_map_worker(
                                        mid,
                                        crate::app::brain_host::map_worker_host::MapWorkerStartArgs {
                                            backend: Some(slug),
                                            ..Default::default()
                                        },
                                        cx,
                                    ) {
                                        app.staff.error = Some(error_message(err));
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                }
                menu
            });

        let run_map = map_id.clone();
        let run_ctrl_btn = if active || reviewing {
            let run_id = run.as_ref().map(|r| r.run_id.clone());
            Button::new("staff-map-worker-pause")
                .debug_selector(|| "staff-map-worker-pause".into())
                .custom(self.staff_danger_style(cx))
                .xsmall()
                .h(px(23.))
                .px(px(8.))
                .rounded(px(6.))
                .label(t("staff.map_worker.btn_pause"))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.pause_map_worker(&run_map, run_id.as_deref(), cx);
                }))
        } else {
            let label = if run.is_some() {
                t("staff.map_worker.btn_resume")
            } else {
                t("staff.map_worker.btn_start")
            };
            Button::new("staff-map-worker-start")
                .debug_selector(|| "staff-map-worker-start".into())
                .custom(self.staff_primary_style(cx))
                .xsmall()
                .h(px(23.))
                .px(px(9.))
                .rounded(px(6.))
                .label(label)
                .on_click(cx.listener(move |app, _, _, cx| {
                    if let Err(err) = app.start_or_resume_map_worker(
                        run_map.clone(),
                        crate::app::brain_host::map_worker_host::MapWorkerStartArgs::default(),
                        cx,
                    ) {
                        app.staff.error = Some(error_message(err));
                        cx.notify();
                    } else {
                        app.staff.ws.map_worker_drawer_open = true;
                    }
                }))
        };

        let mut wrap = div()
            .id("staff-map-worker-bar")
            .debug_selector(|| "staff-map-worker-bar".into())
            .flex_none()
            .px(px(14.))
            .py(px(6.))
            .bg(rgba(self.staff_panel_subtle()))
            .border_b_1()
            .border_color(rgba(self.staff_line()))
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(6.))
                            .child(div().size(px(7.)).rounded_full().bg(rgba(status_color)))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_semibold()
                                    .text_color(rgba(theme.text_primary))
                                    .child(engine_spec),
                            )
                            .child(
                                div()
                                    .px(px(6.))
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(rgba(with_alpha(status_color, 26)))
                                    .text_size(px(10.))
                                    .font_semibold()
                                    .text_color(rgba(status_color))
                                    .child(t(status_key)),
                            )
                            .children(run.as_ref().filter(|_| active && host.is_none()).and_then(|run| {
                                self.render_map_worker_autonomy(&map.id, &run.run_id)
                            }))
                            .when(queued > 0, |row| {
                                row.child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(rgba(self.staff_selected_bg()))
                                        .text_size(px(10.))
                                        .text_color(rgba(theme.accent))
                                        .child(tf(
                                            "staff.map_worker.queued_badge",
                                            &[("count", queued.to_string())],
                                        )),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .flex_wrap()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                Button::new("staff-map-worker-trace-toggle")
                                    .debug_selector(|| "staff-map-worker-trace-toggle".into())
                                    .custom(self.staff_button_style(drawer_open, cx))
                                    .xsmall()
                                    .h(px(23.))
                                    .px(px(8.))
                                    .rounded(px(6.))
                                    .label(if drawer_open {
                                        t("staff.map_worker.btn_collapse_trace")
                                    } else {
                                        t("staff.map_worker.btn_expand_trace")
                                    })
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.staff.ws.map_worker_drawer_open =
                                            !app.staff.ws.map_worker_drawer_open;
                                        cx.notify();
                                    })),
                            )
                            .when(!locked,|row|row.child(engine_btn))
                            .when(!locked && status!=MapWorkerStatus::Completed && run.as_ref().and_then(|r|r.pause_reason.as_deref())!=Some(brain::lane::map_worker_continuation::PAUSE_REASON_REVIEW),|row|row.child(run_ctrl_btn)),
                    ),
            );

        if let Some(r) = run
            .as_ref()
            .filter(|r| r.status == MapWorkerStatus::Running)
        {
            let time = super::task_time::task_time_now((r.last_activity_ms.max(0) / 1000) as u64);
            let label = if brain::session_store::now_ms().saturating_sub(r.last_activity_ms)
                >= 90_000
            {
                t("staff.map_worker.quiet_activity")
            } else {
                match r.activity.as_deref() {
                    Some("staff.map_worker.tool_activity") => t("staff.map_worker.tool_activity"),
                    Some("staff.map_worker.reply_activity") => t("staff.map_worker.reply_activity"),
                    Some("staff.map_worker.plan_activity") => t("staff.map_worker.plan_activity"),
                    _ => t("staff.map_worker.no_activity"),
                }
            };
            let node = r.active_focus_node_id.as_deref().and_then(|id| {
                map.nodes.iter().find(|n| {
                    n.id == id
                        && (map.host_schedule.is_some()
                            || n.status == norma::protocol::NodeStatus::Running)
                })
            });
            let title = node.map_or(String::new(), |n| format!(" · {}", n.title));
            wrap = wrap.child(
                div()
                    .min_w_0()
                    .text_size(px(11.))
                    .text_color(rgba(theme.text_secondary))
                    .child(format!("{time} · {label}{title}")),
            );
        }
        if status == MapWorkerStatus::PausedHitl {
            if let Some(reason) = run
                .as_ref()
                .and_then(|r| r.pause_reason.as_deref())
                .filter(|_| !locked)
            {
                wrap = wrap.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgba(theme.accent_warm))
                        .child(known_error_message(reason).unwrap_or_else(|| {
                            ui::i18n::message("staff.map_worker.pause_hitl", &[])
                        })),
                );
            }
        }
        if let Some(err) = run.as_ref().and_then(|r| r.last_error.as_deref()) {
            wrap = wrap.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgba(theme.destructive))
                    .child(
                        known_error_message(err)
                            .unwrap_or_else(|| ui::i18n::message("staff.operation_failed", &[])),
                    ),
            );
        }
        if shared_repo {
            wrap = wrap.child(
                div()
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .bg(rgba(with_alpha(theme.accent_warm, 20)))
                    .text_size(px(10.5))
                    .text_color(rgba(theme.accent_warm))
                    .child(t("staff.map_worker.shared_repo_hint")),
            );
        }
        if drawer_open {
            wrap = wrap.child(self.render_map_worker_trace_drawer(&map.id, window, cx));
        }
        wrap
    }
}
