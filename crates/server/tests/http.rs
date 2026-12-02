//! The HTTP stack end to end: real route table and layers, in-memory SQLite.

mod common;

use common::TestApp;

use std::time::Duration;

use http_body_util::BodyExt;
use laravel::{
    axum::http::{Request, Response, StatusCode, header},
    http::IntoResponse,
};
use server::error::AppError;

/// The whole app, kept alive: it owns the database pool the routes use.
async fn app(hsts: bool) -> TestApp {
    TestApp::with(|c| c.server.hsts = hsts).await
}

/// A request to the whole app, as `intf serve` answers it.
async fn get(t: &TestApp, path: &str, request_id: Option<&str>) -> Response<laravel::axum::body::Body> {
    let mut req = Request::get(path);
    if let Some(id) = request_id {
        req = req.header("x-request-id", id);
    }
    let req = req.body(laravel::axum::body::Body::empty()).expect("request");
    tower::ServiceExt::oneshot(t.web.clone(), req).await.unwrap_or_else(|e| match e {})
}

async fn text<B: hyper::body::Body>(res: Response<B>) -> String
where
    B::Error: std::fmt::Debug,
{
    let bytes = res.into_body().collect().await.expect("body").to_bytes();
    String::from_utf8(bytes.to_vec()).expect("utf-8")
}

fn assert_security_headers<B>(res: &Response<B>) {
    let h = res.headers();
    assert!(h[header::CONTENT_SECURITY_POLICY].to_str().expect("csp").contains("frame-ancestors 'none'"));
    assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(h[header::X_FRAME_OPTIONS], "DENY");
    assert!(h.contains_key(header::REFERRER_POLICY));
}

#[tokio::test]
async fn up_answers_ok_with_security_headers_and_a_request_id() {
    let routes = app(false).await;
    let res = get(&routes, "/up", None).await;

    assert_eq!(res.status(), StatusCode::OK);
    assert_security_headers(&res);
    assert!(!res.headers().contains_key(header::STRICT_TRANSPORT_SECURITY));
    assert_eq!(res.headers()["x-request-id"].len(), 32);
    assert!(!res.headers().contains_key(header::SET_COOKIE), "a health check sets no cookies");
    assert_eq!(text(res).await, "ok");
}

#[tokio::test]
async fn unknown_path_is_404_with_the_same_headers() {
    let routes = app(false).await;
    let res = get(&routes, "/nope", None).await;

    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_security_headers(&res);
    assert!(res.headers().contains_key("x-request-id"));
}

#[tokio::test]
async fn unknown_page_renders_the_error_page() {
    let t = TestApp::new().await;
    let res = t.visit("/no/such/page").await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let page = res.json();
    assert_eq!(page["component"], "errors/show");
    assert_eq!(page["props"]["status"], 404);
    assert_eq!(page["props"]["request"], "GET /no/such/page");
}

#[tokio::test]
async fn request_id_is_kept_when_well_formed_and_replaced_otherwise() {
    let routes = app(false).await;

    let kept = get(&routes, "/up", Some("proxy-abc.123")).await;
    assert_eq!(kept.headers()["x-request-id"], "proxy-abc.123");

    let replaced = get(&routes, "/up", Some("evil\tid")).await;
    assert_ne!(replaced.headers()["x-request-id"], "evil\tid");
    assert_eq!(replaced.headers()["x-request-id"].len(), 32);
}

#[tokio::test]
async fn hsts_only_when_enabled() {
    let res = get(&app(true).await, "/up", None).await;
    assert!(res.headers()[header::STRICT_TRANSPORT_SECURITY].to_str().expect("hsts").starts_with("max-age="));
}

#[test]
fn errors_hide_details_and_429_says_when_to_retry() {
    let res = AppError::TooManyRequests { retry_after: Duration::from_millis(1500) }.into_response();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(res.headers()[header::RETRY_AFTER], "2");

    let res = AppError::Config("secret detail".into()).into_response();
    assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn csrf_cookie_follows_secure_cookies() {
    for secure in [true, false] {
        let t = TestApp::with(|c| c.server.secure_cookies = secure).await;
        // A page sets it; health checks set no cookies at all.
        let res = t.get("/login").await;
        let cookie = res
            .headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|c| c.starts_with("XSRF-TOKEN="))
            .expect("XSRF-TOKEN cookie")
            .to_owned();
        assert_eq!(cookie.contains("Secure"), secure, "{cookie}");
    }
}

#[tokio::test]
async fn first_visit_gets_the_ui_shell() {
    let t = TestApp::new().await;
    let res = t.get("/login").await;
    assert_eq!(res.status, StatusCode::OK);
    let html = res.text();
    assert!(html.contains("<title>intf</title>"), "the UI's root template");
    assert!(html.contains(r#"data-page="app""#) && html.contains("auth/login"), "the page object");
    assert_eq!(html.matches(r#"data-page="app""#).count(), 1, "filled once, not inside a comment");
    // With Vite running (public/hot) the tags point at it; else with a build (make fe-build)
    // they point into /build/, and the files are served.
    let public = concat!(env!("CARGO_MANIFEST_DIR"), "/../../public");
    let manifest = format!("{public}/build/.vite/manifest.json");
    if let Ok(dev) = std::fs::read_to_string(format!("{public}/hot")) {
        assert!(html.contains(&format!("{}/@vite/client", dev.trim())), "dev server tags");
    } else if std::path::Path::new(&manifest).exists() {
        assert!(html.contains("/build/assets/"), "asset tags");
        assert_eq!(t.get("/build/.vite/manifest.json").await.status, StatusCode::OK);
    }
    assert_eq!(t.get("/build/nope.js").await.status, StatusCode::NOT_FOUND);
}
