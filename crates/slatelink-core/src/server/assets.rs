use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

const INDEX_HTML: &str = include_str!("../../../../web-client/index.html");
const STYLES_CSS: &str = include_str!("../../../../web-client/styles.css");
const APP_JS: &str = include_str!("../../../../web-client/app.js");
const FONT_CSS: &str = include_str!("../../../../web-client/font.css");
const MANIFEST_JSON: &str = include_str!("../../../../web-client/manifest.json");
const ICON_SVG: &str = include_str!("../../../../web-client/icon.svg");
const ICON_192_PNG: &[u8] = include_bytes!("../../../../web-client/icon-192.png");
const ICON_512_PNG: &[u8] = include_bytes!("../../../../web-client/icon-512.png");
const APPLE_TOUCH_ICON_PNG: &[u8] = include_bytes!("../../../../web-client/apple-touch-icon.png");
const SW_JS: &str = include_str!("../../../../web-client/sw.js");
const OFL_TXT: &str = include_str!("../../../../web-client/OFL.txt");

const CSP_HEADER: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self' data:; img-src 'self' blob: data:; connect-src 'self' ws: wss:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

pub fn asset_routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/", get(|| async { html(INDEX_HTML) }))
        .route(
            "/styles.css",
            get(|| async { asset("text/css; charset=utf-8", STYLES_CSS) }),
        )
        .route(
            "/app.js",
            get(|| async { asset("application/javascript; charset=utf-8", APP_JS) }),
        )
        .route(
            "/font.css",
            get(|| async { asset("text/css; charset=utf-8", FONT_CSS) }),
        )
        .route(
            "/manifest.json",
            get(|| async { asset("application/manifest+json", MANIFEST_JSON) }),
        )
        .route(
            "/icon.svg",
            get(|| async { asset("image/svg+xml", ICON_SVG) }),
        )
        .route(
            "/icon-192.png",
            get(|| async { asset_bytes("image/png", ICON_192_PNG) }),
        )
        .route(
            "/icon-512.png",
            get(|| async { asset_bytes("image/png", ICON_512_PNG) }),
        )
        .route(
            "/apple-touch-icon.png",
            get(|| async { asset_bytes("image/png", APPLE_TOUCH_ICON_PNG) }),
        )
        .route("/sw.js", get(|| async { sw_asset(SW_JS) }))
        .route(
            "/OFL.txt",
            get(|| async { asset("text/plain; charset=utf-8", OFL_TXT) }),
        )
}

fn html(body: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, CSP_HEADER),
        ],
        body,
    )
        .into_response()
}

fn asset(content_type: &'static str, body: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=3600"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
        .into_response()
}

fn asset_bytes(content_type: &'static str, body: &'static [u8]) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=86400"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
        .into_response()
}

fn sw_asset(body: &'static str) -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "no-cache"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
        .into_response()
}
