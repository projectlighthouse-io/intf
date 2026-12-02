//! The one Laravel for Rust application a process runs: its env and database come from our
//! config, its CLI is [`crate::commands`], its routes are [`crate::routes`] (pages, in the `web`
//! group) and [`crate::edge`] (health checks, the installer, agent sockets), and its state is
//! given once it exists ([`mount`]).

use std::sync::{Arc, OnceLock};

use laravel::{
    Application,
    foundation::ApplicationBuilder,
    http::middleware::{
        ConvertEmptyStringsToNull, HandleCors, LimitBody, LimitUploads, SecurityHeaders, SpoofMethods, Timeout,
        TrimStrings, TrustHosts,
    },
};

use crate::{config::Config, error::AppError, state::App};

/// Our state, set once it's built. Per application, so tests can run many.
#[derive(Default)]
struct Mounted(OnceLock<App>);

/// The application for `cfg`: `.run()` it from `main`, `.create()` it in tests.
///
/// Laravel's default global middleware that rewrite bodies (trimming, empty strings to null,
/// `_method`), reject hosts other than `APP_URL` (agents dial by IP) or add headers are off:
/// forms keep exact whitespace, and our own headers go on every route ([`crate::edge::Headers`]).
/// Pages keep Laravel's limits (2 MB bodies, 30 s handlers); the agent sockets and the terminal
/// socket opt out.
pub fn configure(cfg: &Config) -> Result<ApplicationBuilder, AppError> {
    let (name, connection) = crate::database::laravel_connection(&cfg.database)?;
    let csp = crate::middleware::csp(&cfg.app.url, cfg.server.dev_origin.as_deref());
    let csp = laravel::axum::http::HeaderValue::from_str(&csp).map_err(|e| AppError::Config(format!("csp: {e}")))?;
    let hsts = cfg.server.hsts;
    let trusted: Arc<[ipnet::IpNet]> = cfg.server.trusted_proxies.clone().into();
    let session = crate::web::SessionSettings::new(cfg);
    let legacy = crate::legacy_sign_in::Capture::new(cfg)?;
    let pages = crate::pages::Pages::new(&cfg.server.root)?;
    let mut providers = Vec::new();
    if let Some(github) = &cfg.socialite.github {
        providers.push(Arc::new(crate::social::Provider::github(github)));
    }
    if let Some(google) = &cfg.socialite.google {
        providers.push(Arc::new(crate::social::Provider::google(google)));
    }
    let web_edge = (trusted.clone(), crate::edge::Headers { csp: csp.clone(), hsts });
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
                let pool = mounted.0.get().map(|state| state.pool.clone());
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
            m.web(|web| crate::web::group(web, web_edge, legacy, pages));
        })
        .with_routing(move |routing, _| {
            routing.web(move |route| crate::routes::register(route, &providers));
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
                route
                    .middleware((laravel::http::layer(tag), crate::edge::Headers { csp: csp.clone(), hsts }))
                    .middleware(LimitBody::none())
                    .middleware(LimitUploads::none())
                    .middleware(Timeout::none())
                    .group(|route| {
                        route.get(proto::JOIN_PATH, crate::agents::join::join);
                        route.get(proto::CONNECT_PATH, crate::agents::connect::connect);
                    });
            });
        })
        .with_commands(|c, _| crate::commands::register(c));
    crate::mailer::configure(app, cfg)
}

/// Give `app` our state. Once per application.
pub async fn mount(app: &Application, state: App) {
    let _ = app.resolve::<Mounted>().await.0.set(state);
}

/// Our state, inside a request or task of the application; `None` before [`mount`].
pub async fn state() -> Option<App> {
    laravel::resolve::<Mounted>().await.ok().and_then(|m| m.0.get().cloned())
}
