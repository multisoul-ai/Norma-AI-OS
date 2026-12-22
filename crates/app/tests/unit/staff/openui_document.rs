//! Verify the offline window boundary without launching a browser.
use super::document;

// A title supplied by the model must stay text in both the attribute and the fallback.
#[test]
fn openui_escapes_markup_and_has_no_inline_code() {
    let hostile = r#""><script>fetch('https://example.org')</script>&"#;
    let html = document::page(hostile, hostile, true, false);
    assert!(
        !html.contains("<script>"),
        "No raw script tag may be injected"
    );
    assert!(
        html.contains("&lt;script&gt;"),
        "The fallback must preserve the literal title"
    );
    assert_eq!(
        html.matches("<script").count(),
        1,
        "Only the bundled renderer can run"
    );
    assert!(
        html.contains("data-theme=\"light\""),
        "Light reading mode must reach the web view"
    );
    assert!(
        document::CSP.contains("connect-src 'none'"),
        "No network calls"
    );
    assert!(
        !document::CSP.contains("unsafe-"),
        "Inline script and eval stay forbidden"
    );
}

// A custom scheme must not serve another host, a path traversal, a fragment or a query.
#[test]
fn openui_only_accepts_the_document_for_navigation() {
    assert!(
        document::can_navigate(document::HOME),
        "The initial page must load"
    );
    for url in [
        "https://example.com",
        "javascript:alert(1)",
        "file:///etc/passwd",
        "norma-openui://panel/panel.js",
        "norma-openui://panel/?a=1",
        "norma-openui://other/",
    ] {
        assert!(
            !document::can_navigate(url),
            "unexpected navigation to {url}"
        );
    }
}
