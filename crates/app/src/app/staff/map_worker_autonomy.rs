use super::MultisoulApp;
use crate::app::brain_host::map_worker_runtime;
use gpui::{div, prelude::*, px, rgba, Div};
use ui::component::StyledExt;
use ui::i18n::text as t;
use ui::icons::with_alpha;

impl MultisoulApp {
    pub(super) fn render_map_worker_autonomy(&self, map_id: &str, run_id: &str) -> Option<Div> {
        let ws_id = self.desktop_workspace.active_id.as_deref()?;
        if !map_worker_runtime::run_autonomy(ws_id, map_id, run_id)?.enabled() {
            return None;
        }
        let warm = self.staff_theme().accent_warm;
        Some(
            div()
                .debug_selector(|| "staff-map-worker-full-active".into())
                .px(px(6.))
                .py(px(1.))
                .rounded_full()
                .bg(rgba(with_alpha(warm, 26)))
                .text_size(px(10.))
                .font_semibold()
                .text_color(rgba(warm))
                .child(t("staff.map_worker.full_active")),
        )
    }
}
