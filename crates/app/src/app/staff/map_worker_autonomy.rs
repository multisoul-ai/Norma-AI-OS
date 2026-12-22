//! 确认仅绑定发起时的推进图和运行。弹窗打开期间 Worker 可能停止或被替换。
use super::{workspace_state::WorkspaceStaffState, MultisoulApp};
use crate::app::brain_host::map_worker_runtime;
use gpui::{div, prelude::*, px, relative, rgba, Context, Div, Window};
use ui::component::{
    button::{Button, ButtonVariants},
    Disableable, Sizable, StyledExt, WindowExt,
};
use ui::i18n::text as t;
use ui::icons::with_alpha;

pub(super) fn target_is_current(
    ws: &WorkspaceStaffState,
    epoch: u64,
    map_id: &str,
    run_id: &str,
) -> bool {
    ws.workspace_epoch == epoch
        && ws.focused_map().is_some_and(|map| {
            map.id == map_id && map.execution_approved && map.host_schedule.is_none()
        })
        && !ws.user_paused_workers.contains(map_id)
        && ws.map_worker_runs.get(map_id).is_some_and(|run| {
            run.map_id == map_id && run.run_id == run_id && run.status.is_active()
        })
}

impl MultisoulApp {
    pub(super) fn worker_full_autonomy(&self, map_id: &str, run_id: &str) -> Option<bool> {
        let ws_id = self.desktop_workspace.active_id.as_deref()?;
        map_worker_runtime::run_autonomy(ws_id, map_id, run_id).map(|scope| scope.enabled())
    }

    pub(super) fn user_set_worker_full_autonomy(
        &mut self,
        map_id: &str,
        run_id: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            return;
        };
        if enabled {
            if map_worker_runtime::enable_autonomy(&ws_id, map_id, run_id) {
                cx.notify();
            }
        } else {
            self.pause_map_worker_run(map_id, run_id, cx);
        }
    }

    pub(super) fn render_map_worker_autonomy(
        &self,
        map_id: &str,
        run_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let enabled = self.worker_full_autonomy(map_id, run_id)?;
        let epoch = self.staff.ws.workspace_epoch;
        if !target_is_current(&self.staff.ws, epoch, map_id, run_id) {
            return None;
        }
        let map_id = map_id.to_owned();
        let run_id = run_id.to_owned();
        let button = if enabled {
            Button::new("staff-map-worker-full-revoke")
                .debug_selector(|| "staff-map-worker-full-revoke".into())
                .custom(self.staff_danger_style(cx))
                .label(t("staff.map_worker.full_revoke"))
        } else {
            Button::new("staff-map-worker-full-open")
                .debug_selector(|| "staff-map-worker-full-open".into())
                .custom(self.staff_tonal_style(cx))
                .label(t("staff.map_worker.full_open"))
        };
        let button = button
            .xsmall()
            .h(px(23.))
            .px(px(8.))
            .rounded(px(6.))
            .on_click(cx.listener(move |app, _, window, cx| {
                if !target_is_current(&app.staff.ws, epoch, &map_id, &run_id)
                    || app.worker_full_autonomy(&map_id, &run_id) != Some(enabled)
                {
                    return;
                }
                if enabled {
                    app.user_set_worker_full_autonomy(&map_id, &run_id, false, cx);
                } else if !window.has_active_dialog(cx) {
                    app.confirm_worker_autonomy(map_id.clone(), run_id.clone(), window, cx);
                }
            }));
        Some(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(6.))
                .when(enabled, |row| {
                    let warm = self.staff_theme().accent_warm;
                    row.child(
                        div()
                            .debug_selector(|| "staff-map-worker-full-active".into())
                            .px(px(6.))
                            .py(px(1.))
                            .rounded_full()
                            .bg(rgba(with_alpha(warm, 26)))
                            .text_size(px(11.))
                            .font_semibold()
                            .text_color(rgba(warm))
                            .child(t("staff.map_worker.full_active")),
                    )
                })
                .child(button),
        )
    }

    fn confirm_worker_autonomy(
        &self,
        map_id: String,
        run_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let epoch = self.staff.ws.workspace_epoch;
        let host = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let app = host.read(cx);
            let theme = app.staff_theme();
            let current = target_is_current(&app.staff.ws, epoch, &map_id, &run_id)
                && app.worker_full_autonomy(&map_id, &run_id) == Some(false);
            let host = host.clone();
            let map_id = map_id.clone();
            let run_id = run_id.clone();
            dialog
                .title(t("staff.map_worker.full_title"))
                .centered()
                .width(px(468.))
                .rounded(px(16.))
                .bg(rgba(theme.panel))
                .border_color(rgba(app.staff_line()))
                .text_color(rgba(theme.text_primary))
                .close_button(false)
                .overlay_closable(false)
                // 对话框获得焦点时按回车不能直接授权。
                .on_ok(|_, _, _| false)
                .child(
                    div()
                        .debug_selector(|| "staff-map-worker-full-dialog".into())
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .text_size(px(13.))
                        .line_height(relative(1.5))
                        .whitespace_normal()
                        .child(t("staff.map_worker.full_scope"))
                        .child(
                            div()
                                .text_color(rgba(theme.accent_warm))
                                .child(t("staff.map_worker.full_risk")),
                        )
                        .child(
                            div()
                                .text_color(rgba(theme.text_secondary))
                                .child(t("staff.map_worker.full_limits")),
                        )
                        .when(!current, |body| {
                            body.child(
                                div()
                                    .text_color(rgba(theme.destructive))
                                    .child(t("staff.map_worker.full_expired")),
                            )
                        }),
                )
                .footer(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            Button::new("staff-map-worker-full-cancel")
                                .debug_selector(|| "staff-map-worker-full-cancel".into())
                                .custom(app.staff_neutral_style(cx))
                                .label(t("staff.map.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("staff-map-worker-full-confirm")
                                .debug_selector(|| "staff-map-worker-full-confirm".into())
                                .custom(app.staff_danger_style(cx))
                                .disabled(!current)
                                .label(t("staff.map_worker.full_confirm"))
                                .on_click(move |_, window, cx| {
                                    host.update(cx, |app, cx| {
                                        if target_is_current(&app.staff.ws, epoch, &map_id, &run_id)
                                            && app.worker_full_autonomy(&map_id, &run_id)
                                                == Some(false)
                                        {
                                            app.user_set_worker_full_autonomy(
                                                &map_id, &run_id, true, cx,
                                            );
                                        }
                                    });
                                    window.close_dialog(cx);
                                }),
                        ),
                )
        });
    }
}
