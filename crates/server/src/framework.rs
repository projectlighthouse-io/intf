//! The one Laravel for Rust application a process runs: its env and database come from our
//! config, its CLI is [`crate::commands`], and its router hands every request it doesn't route
//! to our toolkit `Routes`, which the app is given once its state exists ([`mount`]).

use std::sync::OnceLock;

use http_body_util::BodyExt;
use laravel::{
    Application,
    axum::{self, body::Body},
    foundation::ApplicationBuilder,
    http::middleware::{
        ConvertEmptyStringsToNull, HandleCors, LimitBody, LimitUploads, SecurityHeaders, SpoofMethods, Timeout,
        TrimStrings, TrustHosts,
    },
};
use route::{BoxError, Routes};

use crate::{config::Config, error::AppError, state::App};

/// Our routes and state, set once the state is built. Per application, so tests can run many.
#[derive(Default)]
struct Mounted(OnceLock<(Routes, App)>);

/// The application for `cfg`: `.run()` it from `main`, `.create()` it in tests.
///
/// Laravel's default global middleware rewrite bodies (trimming, empty strings to null,
/// `_method`), reject hosts other than `APP_URL` (agents dial by IP) and add headers, and its
/// limits cap bodies at 2 MB and handlers at 30 s (agent sockets, log streams, restores): all
/// off, so `Routes` sees exactly what it saw before. The router rewrite decides them per group.
pub fn configure(cfg: &Config) -> Result<ApplicationBuilder, AppError> {
    let (name, connection) = crate::database::laravel_connection(&cfg.database)?;
    let csp = crate::middleware::csp(&cfg.app.url, cfg.server.dev_origin.as_deref());
    let csp = laravel::axum::http::HeaderValue::from_str(&csp).map_err(|e| AppError::Config(format!("csp: {e}")))?;
    let hsts = cfg.server.hsts;
    let trusted: std::sync::Arc<[ipnet::IpNet]> = cfg.server.trusted_proxies.clone().into();
    let session = crate::web::SessionSettings::new(cfg);
    let legacy = crate::legacy_sign_in::Capture::new(cfg)?;
    let pages = crate::pages::Pages::new(&cfg.server.root)?;
    let app = Application::configure()
        .replace_env(crate::config::laravel_env(cfg))
        .with_config(move |config, _| {
            config.database.default = name.to_owned();
            config.database.add_connection(name, connection);
            session.apply(config);
        })
        .with_services(|app| {
            app.instance(Mounted::default());
            app.instance(crate::guard::Users);
            // Sessions live in our `sessions` table, through the app's pool once mounted.
            app.sessions().extend(crate::web::DRIVER, |app| async move {
                let mounted = app.resolve::<Mounted>().await?;
                let pool = mounted.0.get().map(|(_, state)| state.pool.clone());
                pool.map(crate::session_store::Sessions)
                    .ok_or_else(|| laravel::Error::new(503, crate::error::AppError::Config("starting".into())))
            });
        })
        .with_auth(|auth, _| {
            auth.session::<crate::guard::Users>();
        })
        .with_errors(|errors, _| crate::pages::error_pages(errors))
        .with_middleware(move |m, _| {
            m.remove::<SecurityHeaders>()
                .remove::<TrustHosts>()
                .remove::<HandleCors>()
                .remove::<SpoofMethods>()
                .remove::<TrimStrings>()
                .remove::<ConvertEmptyStringsToNull>();
            m.web(|web| crate::web::group(web, legacy, pages));
        })
        .with_routing(move |routing, _| {
            routing.routes(move |route| {
                // No session: health checks and the installer, with our security headers.
                route.middleware(crate::edge::Headers { csp: csp.clone(), hsts }).group(|route| {
                    route.get("/up", crate::edge::up);
                    route.get("/health/live", crate::edge::live);
                    route.get("/health/ready", crate::edge::ready);
                    route.get("/install.sh", crate::edge::install_script);
                });
                // Agents: WebSockets, authenticated by their own credential. The client IP
                // (through trusted proxies) is the join limit's key and goes on record.
                let tag = tower::util::MapRequestLayer::new(move |req| crate::client_ip::tag(req, &trusted));
                route.middleware((laravel::http::layer(tag), crate::edge::Headers { csp: csp.clone(), hsts })).group(
                    |route| {
                        route.get(proto::JOIN_PATH, crate::agents::join::join);
                        route.get(proto::CONNECT_PATH, crate::agents::connect::connect);
                    },
                );
                route
                    .fallback(forward)
                    .middleware(LimitBody::none())
                    .middleware(LimitUploads::none())
                    .middleware(Timeout::none());
            });
        })
        .with_commands(|c, _| crate::commands::register(c));
    crate::mailer::configure(app, cfg)
}

/// Give `app` our routes and state. Once per application.
pub async fn mount(app: &Application, routes: Routes, state: App) {
    let _ = app.resolve::<Mounted>().await.0.set((routes, state));
}

/// Our state, inside a request or task of the application; `None` before [`mount`].
pub async fn state() -> Option<App> {
    laravel::resolve::<Mounted>().await.ok().and_then(|m| m.0.get().map(|(_, app)| app.clone()))
}

/// Hand a request Laravel didn't route to the toolkit router.
async fn forward(req: axum::extract::Request) -> axum::response::Response {
    let routes = match laravel::resolve::<Mounted>().await {
        Ok(m) => m.0.get().map(|(routes, _)| routes.clone()),
        Err(_) => None,
    };
    let Some(routes) = routes else {
        return axum::response::IntoResponse::into_response((axum::http::StatusCode::SERVICE_UNAVAILABLE, "starting"));
    };
    let req = req.map(|b| b.map_err(|e| Box::new(e) as BoxError).boxed_unsync());
    routes.handle(req).await.map(Body::new)
}
