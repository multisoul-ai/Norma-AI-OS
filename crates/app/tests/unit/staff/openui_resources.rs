use super::*;

// Serve exactly one private document and its two bundled assets. No alias, traversal or
// non-GET request may reach even the local resources.
#[test]
fn openui_protocol_is_closed() {
    let get = |url: &str| resource(Request::get(url).body(vec![]).unwrap(), b"mock");
    for suffix in ["", "panel.css", "panel.js"] {
        let result = get(&format!("{}{suffix}", document::HOME));
        assert_eq!(result.status(), 200, "allow bundled asset {suffix}");
        assert_eq!(
            result.headers()["Content-Security-Policy"],
            document::CSP,
            "all responses carry CSP"
        );
        assert!(!result.body().is_empty(), "bundled content is present");
    }
    for url in [
        "https://panel/panel.js",
        "norma-openui://other/",
        "norma-openui://panel/../panel.js",
        "norma-openui://panel/panel.js?source=external",
    ] {
        assert_eq!(get(url).status(), 404, "deny resource {url}");
    }
    let post = Request::post(document::HOME).body(vec![]).unwrap();
    assert_eq!(resource(post, b"mock").status(), 404, "no write API");
}
