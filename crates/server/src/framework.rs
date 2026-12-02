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

use crate::{config::Config, error::AppError};

/// Our routes, set once the app's state is built. Per application, so tests can run many.
#[derive(Default)]
struct Mounted(OnceLock<Routes>);

/// The application for `cfg`: `.run()` it from `main`, `.create()` it in tests.
///
/// Laravel's default global middleware rewrite bodies (trimming, empty strings to null,
/// `_method`), reject hosts other than `APP_URL` (agents dial by IP) and add headers, and its
/// limits cap bodies at 2 MB and handlers at 30 s (agent sockets, log streams, restores): all
/// off, so `Routes` sees exactly what it saw before. The router rewrite decides them per group.
pub fn configure(cfg: &Config) -> Result<ApplicationBuilder, AppError> {
    let (name, connection) = crate::database::laravel_connection(&cfg.database)?;
    let app = Application::configure()
        .replace_env(crate::config::laravel_env(cfg))
        .with_config(move |config, _| {
            config.database.default = name.to_owned();
            config.database.add_connection(name, connection);
        })
        .with_services(|app| {
            app.instance(Mounted::default());
        })
        .with_middleware(|m, _| {
            m.remove::<SecurityHeaders>()
                .remove::<TrustHosts>()
                .remove::<HandleCors>()
                .remove::<SpoofMethods>()
                .remove::<TrimStrings>()
                .remove::<ConvertEmptyStringsToNull>();
        })
        .with_routing(|routing, _| {
            routing.routes(|route| {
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

/// Give `app` our routes. Once per application.
pub async fn mount(app: &Application, routes: Routes) {
    let _ = app.resolve::<Mounted>().await.0.set(routes);
}

/// Hand a request Laravel didn't route to the toolkit router.
async fn forward(req: axum::extract::Request) -> axum::response::Response {
    let routes = match laravel::resolve::<Mounted>().await {
        Ok(m) => m.0.get().cloned(),
        Err(_) => None,
    };
    let Some(routes) = routes else {
        return axum::response::IntoResponse::into_response((axum::http::StatusCode::SERVICE_UNAVAILABLE, "starting"));
    };
    let req = req.map(|b| b.map_err(|e| Box::new(e) as BoxError).boxed_unsync());
    routes.handle(req).await.map(Body::new)
}
