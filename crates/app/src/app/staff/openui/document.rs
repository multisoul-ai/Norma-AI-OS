//! The only navigable document, served from memory in a private web view.
pub(super) const HOME: &str = "norma-openui://panel/";
pub(super) const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; object-src 'none'";

pub(super) fn can_navigate(url: &str) -> bool {
    url == HOME
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub(super) fn page(payload: &str, fallback: &str, light: bool, chinese: bool) -> String {
    let theme = if light { "light" } else { "dark" };
    let lang = if chinese { "zh-CN" } else { "en" };
    // The renderer consumes a data attribute, never interpolated JavaScript or model-supplied DSL.
    format!(
        r#"<!doctype html><html lang="{lang}" data-theme="{theme}"><head><meta charset="utf-8">
<link rel="stylesheet" href="/panel.css"><script defer src="/panel.js"></script></head>
<body><div id="root" data-payload="{}">{}</div></body></html>"#,
        escape(payload),
        escape(fallback)
    )
}
