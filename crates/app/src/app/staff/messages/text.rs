pub(super) mod user;

use super::tokens;
use gpui::{div, img, linear_color_stop, linear_gradient, prelude::*, px, rgba, Div};
use ui::component::StyledExt;

/// Norma 署名：与桌面首页一致的渐变描边头像、在线点和紫色名字。
pub(in crate::app::staff) fn staff_byline(app: &crate::app::MultisoulApp) -> Div {
    staff_byline_with_time(app, None)
}

/// 独立 Norma 渐变描边圆形头像（含在线绿点），复用于消息署名与空态欢迎区。
pub(in crate::app::staff) fn staff_avatar_badge(app: &crate::app::MultisoulApp, size: f32) -> Div {
    let theme = app.staff_theme();
    let dot = (size * 0.30).clamp(9.0, 14.0);
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .p(px(2.))
        .bg(linear_gradient(
            140.,
            linear_color_stop(rgba(0x8e7cf8ff), 0.),
            linear_color_stop(rgba(0x6fd3e8ff), 1.),
        ))
        .child(
            img(crate::assets::NORMA_CALM_ASSET)
                .size_full()
                .rounded_full()
                .object_fit(gpui::ObjectFit::Cover),
        )
        .child(
            div()
                .absolute()
                .right(px(-1.))
                .bottom(px(-1.))
                .size(px(dot))
                .rounded_full()
                .border_2()
                .border_color(rgba(theme.panel))
                .bg(rgba(theme.success)),
        )
}

/// 带可选右对齐 `HH:MM` 时间戳的 Norma 署名行。
pub(in crate::app::staff) fn staff_byline_with_time(
    app: &crate::app::MultisoulApp,
    time_label: Option<String>,
) -> Div {
    let theme = app.staff_theme();
    let light = app.theme.is_light();
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens::SPACE_8))
                .text_size(px(tokens::LABEL_TEXT))
                .child(staff_avatar_badge(app, 36.0))
                .child(
                    div()
                        .font_medium()
                        .text_color(rgba(if light { 0x5b4bd6ff } else { 0xb9b0faff }))
                        .child("Norma"),
                )
                .child(
                    div()
                        .text_size(px(tokens::META_TEXT))
                        .text_color(rgba(theme.text_secondary))
                        .child(ui::i18n::text("staff.coordination")),
                ),
        )
        .when_some(time_label, |row, ts| {
            row.child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgba(theme.text_tertiary))
                    .child(ts),
            )
        })
}
