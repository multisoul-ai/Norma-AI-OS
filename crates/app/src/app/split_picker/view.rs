//! 分屏预览幽灵槽与 Material 风格选卡浮层渲染。

use super::super::chrome::chrome_shadow;
use super::super::MultisoulApp;
use super::{
    command_for_split_card_kind, split_kind_icon, split_kind_title, split_picker_row_selector,
};
use crate::canvas::geometry::node_card_radius_px;
use crate::shortcuts::{keystroke_label, ShortcutCommandId};
use canvas::{CanvasRect, SplitDirection, Viewport};
use gpui::{
    div, prelude::*, px, rgba, AnyElement, Context, Div, FontWeight, MouseButton, ScrollHandle,
    Window,
};
use runtime::{PendingSplitMode, SplitCardKind};
use ui::icons::{toolbar_icon, with_alpha};
use ui::Theme;

// 恰好容纳 6 行（6 × 34px + 5 × 2px 间距 = 214px），避免底部裁切露出下一行边角。
const SPLIT_PICKER_LIST_HEIGHT_PX: f32 = 214.0;

impl MultisoulApp {
    pub(crate) fn render_split_overlay(
        &self,
        vp: Viewport,
        win_w: f32,
        win_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(session) = self.interaction.split_flow.session() else {
            return Vec::new();
        };
        let area = self.canvas_area_for_screen_size(vp, win_w, win_h);
        let Some(preview_canvas) = self.split_preview_canvas_rect(session.mode, area, vp.zoom)
        else {
            return Vec::new();
        };
        let preview_screen = screen_rect_from_canvas(vp, preview_canvas);
        let picker_rect = self.picker_rect_for_preview(preview_screen, win_w, win_h);
        let theme = self.theme;
        let blocked = matches!(
            session.mode,
            PendingSplitMode::Split {
                direction,
                availability,
                ..
            } if !availability.allows(direction)
        );
        let accent = if blocked {
            theme.accent_orange
        } else {
            theme.accent_blue
        };
        let ghost = div()
            .id("split-preview-slot")
            .debug_selector(|| "split-preview-slot".to_string())
            .absolute()
            .left(px(preview_screen.origin.x))
            .top(px(preview_screen.origin.y))
            .w(px(preview_screen.size.x.max(24.0)))
            .h(px(preview_screen.size.y.max(24.0)))
            .rounded(px(node_card_radius_px(vp.zoom)))
            .border_2()
            .border_color(rgba(with_alpha(accent, 0xb8)))
            .bg(rgba(with_alpha(accent, 0x1a)))
            .into_any_element();

        let picker = self.render_split_picker(picker_rect, blocked, window, cx);
        vec![ghost, picker.into_any_element()]
    }

    fn render_split_picker(
        &self,
        rect: CanvasRect,
        blocked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let session = self
            .interaction
            .split_flow
            .session()
            .expect("render_split_picker 仅在分屏态打开时调用");
        let items = self.interaction.split_flow.filtered_items();
        let last_kind = self.interaction.split_flow.last_kind();
        let right_key = keystroke_label(
            self.shortcuts
                .current_keystroke(ShortcutCommandId::SplitRight),
        );
        let down_key = keystroke_label(
            self.shortcuts
                .current_keystroke(ShortcutCommandId::SplitDown),
        );
        let scroll = window
            .use_keyed_state("split-card-picker-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        if !items.is_empty() {
            scroll.scroll_to_item(session.selected_index.min(items.len() - 1));
        }

        let heading = match session.mode {
            PendingSplitMode::Split {
                direction: SplitDirection::Right,
                ..
            } => ui::i18n::text("chrome.split_right"),
            PendingSplitMode::Split {
                direction: SplitDirection::Down,
                ..
            } => ui::i18n::text("chrome.split_down"),
            PendingSplitMode::FirstCard => ui::i18n::text("chrome.split_first_card"),
        };

        let direction_bar = match session.mode {
            PendingSplitMode::Split {
                direction,
                availability,
                ..
            } => Some(
                div()
                    .flex()
                    .gap(px(6.0))
                    .child(direction_pill(
                        theme,
                        "split-picker-dir-right",
                        format!("{}  {right_key}", ui::i18n::text("chrome.split_right")),
                        direction == SplitDirection::Right,
                        availability.can_right,
                        cx.listener(|app, _, window, cx| {
                            app.on_split_direction_shortcut(SplitDirection::Right, window, cx);
                        }),
                    ))
                    .child(direction_pill(
                        theme,
                        "split-picker-dir-down",
                        format!("{}  {down_key}", ui::i18n::text("chrome.split_down")),
                        direction == SplitDirection::Down,
                        availability.can_down,
                        cx.listener(|app, _, window, cx| {
                            app.on_split_direction_shortcut(SplitDirection::Down, window, cx);
                        }),
                    )),
            ),
            PendingSplitMode::FirstCard => None,
        };

        let blocked_banner = blocked.then(|| {
            let text = match session.mode {
                PendingSplitMode::Split {
                    direction: SplitDirection::Right,
                    availability,
                    ..
                } if availability.can_down => ui::i18n::format(
                    "chrome.split_picker_blocked_right",
                    &[("shortcut", down_key.clone())],
                ),
                PendingSplitMode::Split {
                    direction: SplitDirection::Down,
                    availability,
                    ..
                } if availability.can_right => ui::i18n::format(
                    "chrome.split_picker_blocked_down",
                    &[("shortcut", right_key.clone())],
                ),
                _ => ui::i18n::text("chrome.split_picker_blocked").to_string(),
            };
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(rgba(with_alpha(theme.accent_orange, 0x1e)))
                .border_1()
                .border_color(rgba(with_alpha(theme.accent_orange, 0x66)))
                .text_size(px(11.0))
                .text_color(rgba(theme.accent_orange))
                .child(text)
        });

        let query_line = if session.query.is_empty() {
            ui::i18n::text("chrome.split_picker_hint").to_string()
        } else {
            ui::i18n::format(
                "chrome.split_picker_filter",
                &[("query", session.query.clone())],
            )
        };

        let mut list = div()
            .id("split-card-picker-list")
            .w_full()
            .max_h(px(SPLIT_PICKER_LIST_HEIGHT_PX))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .flex()
            .flex_col()
            .gap(px(2.0));

        if items.is_empty() {
            list = list.child(
                div()
                    .py(px(18.0))
                    .text_center()
                    .text_size(px(12.0))
                    .text_color(rgba(theme.text_tertiary))
                    .child(ui::i18n::text("chrome.split_picker_empty")),
            );
        } else {
            for (index, kind) in items.into_iter().enumerate() {
                list = list.child(self.render_picker_row(
                    kind,
                    index == session.selected_index,
                    kind == last_kind,
                    cx,
                ));
            }
        }

        div()
            .id("split-card-picker")
            .debug_selector(|| "split-card-picker".to_string())
            .occlude()
            .absolute()
            .left(px(rect.origin.x))
            .top(px(rect.origin.y))
            .w(px(rect.size.x))
            .max_h(px(rect.size.y))
            .p(px(10.0))
            .rounded(px(14.0))
            .border_1()
            .border_color(rgba(with_alpha(theme.edge_highlight, 0x48)))
            .shadow(chrome_shadow(theme))
            .bg(rgba(with_alpha(theme.panel, 0xf6)))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px(px(2.0))
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgba(theme.text_primary))
                    .child(heading),
            )
            .children(direction_bar)
            .children(blocked_banner)
            .child(
                div()
                    .px(px(2.0))
                    .text_size(px(10.5))
                    .text_color(rgba(if session.query.is_empty() {
                        theme.text_tertiary
                    } else {
                        theme.accent_cyan
                    }))
                    .child(query_line),
            )
            .child(list)
            .child(
                div()
                    .pt(px(4.0))
                    .border_t_1()
                    .border_color(rgba(with_alpha(theme.edge_highlight, 0x20)))
                    .px(px(2.0))
                    .text_size(px(10.5))
                    .text_color(rgba(theme.text_tertiary))
                    .child(ui::i18n::text("chrome.split_picker_footer")),
            )
    }

    fn render_picker_row(
        &self,
        kind: SplitCardKind,
        selected: bool,
        is_last: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let selector = split_picker_row_selector(kind);
        let badge = self.shortcut_badge_for_kind(kind);
        let row_bg = if selected {
            with_alpha(theme.accent_blue, 0x30)
        } else {
            0x00000000
        };
        let row_border = if selected {
            with_alpha(theme.accent_blue, 0x7a)
        } else {
            0x00000000
        };
        div()
            .id(selector)
            .debug_selector(move || selector.to_string())
            .flex_none()
            .h(px(34.0))
            .px(px(10.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(rgba(row_border))
            .bg(rgba(row_bg))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .cursor_pointer()
            .hover(move |s| {
                s.bg(rgba(with_alpha(
                    if selected {
                        theme.accent_blue
                    } else {
                        theme.edge_highlight
                    },
                    if selected { 0x3e } else { 0x1e },
                )))
            })
            .active(move |s| s.bg(rgba(with_alpha(theme.accent_blue, 0x4c))))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, window, cx| {
                app.confirm_split_kind_from_ui(kind, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_w(px(0.0))
                    .child(toolbar_icon(
                        split_kind_icon(kind),
                        theme.text_primary,
                        15.0,
                    ))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(if selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(rgba(theme.text_primary))
                            .child(split_kind_title(kind)),
                    )
                    .when(is_last, |row| {
                        row.child(
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(5.0))
                                .bg(rgba(with_alpha(theme.accent_cyan, 0x22)))
                                .text_size(px(10.0))
                                .text_color(rgba(theme.accent_cyan))
                                .child(ui::i18n::text("chrome.split_picker_last")),
                        )
                    }),
            )
            .when_some(badge, |row, badge| {
                row.child(
                    div()
                        .flex_none()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(5.0))
                        .bg(rgba(with_alpha(theme.edge_highlight, 0x18)))
                        .text_size(px(10.5))
                        .text_color(rgba(theme.text_secondary))
                        .child(badge),
                )
            })
    }

    fn shortcut_badge_for_kind(&self, kind: SplitCardKind) -> Option<String> {
        let cmd = command_for_split_card_kind(kind);
        let configured = self
            .shortcuts
            .current_keystroke(cmd)
            .map(|raw| keystroke_label(Some(raw)));
        match (kind.digit_slot(), configured) {
            (Some(digit), Some(key)) => Some(format!("{digit} · {key}")),
            (Some(digit), None) => Some(digit.to_string()),
            (None, Some(key)) => Some(key),
            (None, None) => None,
        }
    }
}

pub(super) fn screen_rect_from_canvas(vp: Viewport, rect: CanvasRect) -> CanvasRect {
    let origin = vp.canvas_to_screen(rect.origin);
    CanvasRect::new(
        origin.x,
        origin.y,
        rect.size.x * vp.zoom,
        rect.size.y * vp.zoom,
    )
}

fn direction_pill(
    theme: Theme,
    id: &'static str,
    label: String,
    selected: bool,
    enabled: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    let fill = if selected {
        with_alpha(theme.accent_blue, 0x36)
    } else {
        with_alpha(theme.edge_highlight, 0x10)
    };
    let border = if selected {
        with_alpha(theme.accent_blue, 0x84)
    } else {
        with_alpha(theme.edge_highlight, 0x24)
    };
    let text = if !enabled {
        theme.text_tertiary
    } else if selected {
        theme.text_primary
    } else {
        theme.text_secondary
    };
    let pill = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex_1()
        .h(px(26.0))
        .px(px(8.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(rgba(border))
        .bg(rgba(fill))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.0))
        .text_color(rgba(text))
        .child(label);
    if enabled {
        div().flex_1().child(
            pill.cursor_pointer()
                .hover(move |s| s.bg(rgba(with_alpha(theme.accent_blue, 0x48))))
                .active(move |s| s.bg(rgba(with_alpha(theme.accent_blue, 0x5c))))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(on_click),
        )
    } else {
        div().flex_1().opacity(0.5).child(pill)
    }
}
