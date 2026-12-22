//! A separate NSWindow with a private, origin-locked WebKit child. No browser profile or IPC.
use super::{document, MultisoulApp, Scope};
use gpui::{
    div, prelude::*, px, rgba, size, AnyWindowHandle, Bounds, Context, TitlebarOptions, Window,
    WindowBounds, WindowOptions,
};
use std::borrow::Cow;
use ui::component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    Root, Sizable,
};
use ui::i18n::{text as t, Locale};
use wry::http::{Method, Request, Response};

const BAR: f32 = 44.;
const JS: &[u8] = include_bytes!("../../../../openui/panel.js");
const CSS: &[u8] = include_bytes!("../../../../openui/panel.css");

fn resource(request: Request<Vec<u8>>, page: &[u8]) -> Response<Cow<'static, [u8]>> {
    let url = request.uri().to_string();
    let (mime, body): (_, Cow<'static, [u8]>) = match (request.method(), url.as_str()) {
        (&Method::GET, document::HOME) => ("text/html; charset=utf-8", Cow::Owned(page.to_vec())),
        (&Method::GET, "norma-openui://panel/panel.js") => ("text/javascript", Cow::Borrowed(JS)),
        (&Method::GET, "norma-openui://panel/panel.css") => ("text/css", Cow::Borrowed(CSS)),
        _ => {
            return Response::builder()
                .status(404)
                .body(Cow::Borrowed(&[][..]))
                .unwrap()
        }
    };
    Response::builder()
        .header("Content-Type", mime)
        .header("Content-Security-Policy", document::CSP)
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        .body(body)
        .expect("fixed OpenUI response headers")
}

fn bounds(window: &Window) -> wry::Rect {
    let viewport = window.viewport_size();
    wry::Rect {
        position: wry::dpi::LogicalPosition::new(0., BAR as f64).into(),
        size: wry::dpi::LogicalSize::new(
            f32::from(viewport.width) as f64,
            (f32::from(viewport.height) - BAR).max(1.) as f64,
        )
        .into(),
    }
}

fn webview(window: &Window, page: String) -> wry::Result<wry::WebView> {
    wry::WebViewBuilder::new()
        .with_incognito(true)
        .with_devtools(false)
        .with_back_forward_navigation_gestures(false)
        .with_custom_protocol("norma-openui".into(), move |_, req| {
            resource(req, page.as_bytes())
        })
        .with_navigation_handler(|url| document::can_navigate(&url))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_bounds(bounds(window))
        .with_url(document::HOME)
        .build_as_child(window)
}

struct Panel {
    view: Option<wry::WebView>,
    fallback: String,
    parent: AnyWindowHandle,
    light: bool,
    _parent_close: gpui::Subscription,
}

pub(super) fn open(
    payload: &str,
    fallback: String,
    light: bool,
    scope: Scope,
    source: &Window,
    cx: &mut Context<MultisoulApp>,
) -> anyhow::Result<AnyWindowHandle> {
    let display = source.display(cx).map(|d| d.id());
    let parent = source.window_handle();
    let owner = cx.entity();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            display,
            size(px(720.), px(560. + BAR)),
            cx,
        ))),
        window_min_size: Some(size(px(360.), px(320.))),
        display_id: display,
        titlebar: Some(TitlebarOptions {
            title: Some("OpenUI".into()),
            appears_transparent: true,
            traffic_light_position: Some(gpui::point(px(15.), px(15.))),
        }),
        ..Default::default()
    };
    let page = document::page(payload, &fallback, light, Locale::current() == Locale::ZhCn);
    let handle = cx.open_window_sync(options, |window, cx| {
        let handle = window.window_handle();
        let panel = cx.new(|cx: &mut Context<Panel>| {
            let close = cx.on_window_closed(move |cx, id| {
                if id == parent.window_id() {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            });
            cx.observe_in(&owner, window, move |_, owner, window, cx| {
                if !scope.matches(owner.read(cx)) {
                    window.remove_window();
                }
            })
            .detach();
            cx.observe_release_in(&owner, window, |_, _, window, _| window.remove_window())
                .detach();
            cx.observe_window_bounds(window, |panel, window, _| {
                if let Some(view) = &panel.view {
                    let _ = view.set_bounds(bounds(window));
                }
            })
            .detach();
            let view = webview(window, page)
                .map_err(|error| {
                    tracing::warn!(%error, "OpenUI initialization failed");
                })
                .ok();
            if let Some(view) = &view {
                let _ = view.focus();
            }
            Panel {
                view,
                fallback,
                parent,
                light,
                _parent_close: close,
            }
        });
        cx.new(|cx| Root::new(panel, window, cx))
    })?;
    Ok(handle.into())
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (bg, fg, tint, hover) = if self.light {
            (0xf6f7f9ff, 0x232930ff, 0x0000000d, 0x0000001a)
        } else {
            (0x191b1fff, 0xf4f5f6ff, 0xffffff12, 0xffffff24)
        };
        let parent = self.parent;
        div()
            .size_full()
            .bg(rgba(bg))
            .text_color(rgba(fg))
            .text_sm()
            .child(
                div()
                    .h(px(BAR))
                    .pl(px(84.))
                    .pr(px(12.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(t("staff.openui.name"))
                    .child(
                        Button::new("return-to-staff")
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .color(rgba(tint).into())
                                    .foreground(rgba(fg).into())
                                    .hover(rgba(hover).into())
                                    .active(rgba(0x4488ee55).into()),
                            )
                            .small()
                            .label(t("staff.openui.back"))
                            .on_click(move |_, window, cx| {
                                window.remove_window();
                                cx.defer(move |cx| {
                                    let _ =
                                        parent.update(cx, |_, window, _| window.activate_window());
                                });
                            }),
                    ),
            )
            .when(self.view.is_none(), |d| {
                d.child(
                    div()
                        .id("openui-fallback")
                        .p_4()
                        .size_full()
                        .overflow_y_scroll()
                        .child(self.fallback.clone()),
                )
            })
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/staff/openui_resources.rs"]
mod tests;
