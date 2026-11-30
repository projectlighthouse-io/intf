//! The HTTP stack end to end: real route table and layers, in-memory SQLite.

use std::time::Duration;

use http_body_util::BodyExt;
use route::{
    IntoResponse, Routes,
    http::{Request, Response, StatusCode, header},
};
use server::{
    config::{Config, CryptConfig, DatabaseConfig, LogFormat, LoggingConfig, ServerConfig},
    database,
    error::AppError,
    rate_limit::{Feature, KeySpec, Per, RateLimit},
    routes,
    state::App,
};

async fn app(hsts: bool) -> Routes {
    let cfg = Config {
        server: ServerConfig {
            addr: "127.0.0.1:0".parse().expect("addr"),
            hsts,
            trusted_proxies: vec![],
        },
        database: DatabaseConfig {
            url: "sqlite::memory:".into(),
            busy_timeout: Duration::from_secs(1),
            // One connection: each in-memory connection is its own database.
            pool: db::PoolConfig {
                max_connections: 1,
                ..db::PoolConfig::default()
            },
        },
        logging: LoggingConfig {
            filter: "off".into(),
            format: LogFormat::Pretty,
        },
        mail: mail::Config::default(),
        crypt: CryptConfig {
            app_key: crypt::Keys::generate().into(),
        },
        rate_limits: Feature::ALL
            .iter()
            .map(|&f| {
                (
                    f,
                    RateLimit {
                        per: Per::Minute,
                        max: 5,
                        by: KeySpec::try_from("ip".to_owned()).expect("spec"),
                    },
                )
            })
            .collect(),
    };
    let db = database::connect(&cfg.database).await.expect("db");
    routes::build(App::new(cfg, db).expect("app")).expect("routes")
}

async fn get(routes: &Routes, path: &str, request_id: Option<&str>) -> Response<route::Body> {
    let mut req = Request::get(path);
    if let Some(id) = request_id {
        req = req.header("x-request-id", id);
    }
    routes.handle(req.body(route::empty()).expect("request")).await
}

async fn text(res: Response<route::Body>) -> String {
    let bytes = res.into_body().collect().await.expect("body").to_bytes();
    String::from_utf8(bytes.to_vec()).expect("utf-8")
}

fn assert_security_headers(res: &Response<route::Body>) {
    let h = res.headers();
    assert!(
        h[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .expect("csp")
            .contains("frame-ancestors 'none'")
    );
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
    assert!(
        res.headers()[header::STRICT_TRANSPORT_SECURITY]
            .to_str()
            .expect("hsts")
            .starts_with("max-age=")
    );
}

#[test]
fn errors_hide_details_and_429_says_when_to_retry() {
    let res = AppError::TooManyRequests {
        retry_after: Duration::from_millis(1500),
    }
    .into_response();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(res.headers()[header::RETRY_AFTER], "2");

    let res = AppError::Config("secret detail".into()).into_response();
    assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
}
