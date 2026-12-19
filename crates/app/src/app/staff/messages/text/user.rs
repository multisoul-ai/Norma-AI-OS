use super::super::*;
use gpui::{img, rgba, ObjectFit};
use std::path::PathBuf;

pub(in crate::app::staff) fn render_workspace_user_bubble(
    app: &MultisoulApp,
    index: usize,
    text: &str,
    highlighted: bool,
    window: &mut Window,
    cx: &mut Context<MultisoulApp>,
) -> AnyElement {
    let theme = app.staff_theme();
    let (visible, paths) = norma::protocol::image_message_parts(text);
    let markdown = visible.contains("http://") || visible.contains("https://");
    let mut bubble = div()
        .flex_shrink_1()
        .min_w_0()
        .debug_selector(move || format!("staff-user-bubble-{index}"))
        .max_w(relative(0.78))
        .px(px(tokens::SPACE_16))
        .py(px(tokens::SPACE_12))
        .rounded(px(tokens::BUBBLE_RADIUS))
        .rounded_br(px(tokens::SPACE_4))
        .bg(rgba(theme.panel_high))
        .when(highlighted, |b| {
            b.border_1().border_color(rgba(theme.accent))
        });
    if !visible.is_empty() {
        let id = gpui::SharedString::from(format!("ws-user-text-{index}"));
        let body: AnyElement = if markdown {
            crate::app::staff::register_link_target(window, cx);
            ui::component::text::TextView::markdown(
                id,
                crate::preview::rich_link::linkify_plain_text(&visible),
            )
            .on_link_click(crate::app::staff::handle_link_click)
            .selectable(true)
            .h_auto()
            .flex_none()
            .into_any_element()
        } else {
            div()
                .h_auto()
                .flex_none()
                .child(ui::base::SelectableText::new(id, visible))
                .into_any_element()
        };
        bubble = bubble.child(
            div()
                .debug_selector(move || format!("staff-user-text-{index}"))
                .when(!paths.is_empty(), |t| t.mb(px(tokens::SPACE_8)))
                .child(body),
        );
    }
    let image_count = paths.len();
    for (image_index, path) in paths.into_iter().enumerate() {
        bubble = bubble.child(
            div()
                .id(gpui::ElementId::named_usize(
                    format!("ws-user-image-{index}"),
                    image_index,
                ))
                .w(px(220.))
                .max_w_full()
                .h(px(160.))
                .flex_none()
                .when(image_index + 1 < image_count, |i| i.mb(px(tokens::SPACE_8)))
                .rounded(px(12.))
                .child(
                    img(PathBuf::from(path))
                        .w_full()
                        .h(px(160.))
                        .max_h(px(160.))
                        .rounded(px(12.))
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(|| {
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(ui::i18n::text("staff.image_unavailable"))
                                .into_any_element()
                        }),
                ),
        );
    }
    message_column()
        .child(
            div()
                .w_full()
                .max_w(px(tokens::READING_WIDTH))
                .min_w_0()
                .block()
                .flex_none()
                .child(div().w_full().flex().justify_end().child(bubble)),
        )
        .into_any_element()
}

pub(in crate::app::staff::messages) struct User<'a>(pub &'a TaskMessage);

impl MessageBlock for User<'_> {
    fn render(
        &self,
        ctx: &BlockCtx,
        window: &mut Window,
        cx: &mut Context<MultisoulApp>,
    ) -> AnyElement {
        let (task, index) = (ctx.task, ctx.index);
        let theme = ctx.app.staff_theme();
        let message = self.0;
        // 块级行先拿到列宽，再让横向 flex 在这个确定宽度里把气泡收到 78% 并靠右。
        // 直接用纵向 flex 时，百分比宽度在最小内容测量里不生效，中文会一字一行把行高撑开。
        let mut row = div()
            .debug_selector(move || format!("staff-user-row-{index}"))
            .w_full()
            .max_w(px(tokens::READING_WIDTH))
            .block()
            .flex_none();
        if let TaskMessage::User { text } = message {
            let (visible, paths) = norma::protocol::image_message_parts(text);
            let markdown = visible.contains("http://") || visible.contains("https://");
            let mut bubble = div()
                .flex_none()
                .min_w_0()
                .debug_selector(move || format!("staff-user-bubble-{index}"))
                .max_w(relative(0.78))
                .px(px(tokens::SPACE_16))
                .py(px(tokens::SPACE_12))
                .rounded(px(tokens::BUBBLE_RADIUS))
                .rounded_br(px(tokens::SPACE_4))
                .bg(rgba(theme.panel_high));
            if !visible.is_empty() {
                let id = gpui::SharedString::from(format!("staff-user-text-{}-{index}", task.id));
                let text: AnyElement = if markdown {
                    crate::app::staff::register_link_target(window, cx);
                    ui::component::text::TextView::markdown(
                        id,
                        crate::preview::rich_link::linkify_plain_text(&visible),
                    )
                    .on_link_click(crate::app::staff::handle_link_click)
                    .selectable(true)
                    .h_auto()
                    .flex_none()
                    .into_any_element()
                } else {
                    div()
                        .h_auto()
                        .flex_none()
                        .child(ui::base::SelectableText::new(id, visible))
                        .into_any_element()
                };
                bubble = bubble.child(
                    div()
                        .debug_selector(move || format!("staff-user-text-{index}"))
                        .when(!paths.is_empty(), |text| text.mb(px(tokens::SPACE_8)))
                        .child(text),
                );
            }
            let image_count = paths.len();
            for (image_index, path) in paths.into_iter().enumerate() {
                bubble = bubble.child(
                    div()
                        .id(gpui::ElementId::named_usize(
                            format!("staff-user-image-{index}"),
                            image_index,
                        ))
                        .debug_selector(move || format!("staff-user-image-{index}-{image_index}"))
                        .w(px(220.))
                        .max_w_full()
                        .h(px(160.))
                        .flex_none()
                        .when(image_index + 1 < image_count, |image| {
                            image.mb(px(tokens::SPACE_8))
                        })
                        .rounded(px(12.))
                        .child(
                            img(PathBuf::from(path))
                                .debug_selector(move || {
                                    format!("staff-user-image-content-{index}-{image_index}")
                                })
                                .w_full()
                                .h(px(160.))
                                .max_h(px(160.))
                                .rounded(px(12.))
                                .object_fit(ObjectFit::Contain)
                                .with_fallback(|| {
                                    div()
                                        .size_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(ui::i18n::text("staff.image_unavailable"))
                                        .into_any_element()
                                }),
                        ),
                );
            }
            row = row.child(div().w_full().flex().justify_end().child(bubble));
        }
        row.into_any_element()
    }
}
