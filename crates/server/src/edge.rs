//! Routes that need no session, as Laravel for Rust handlers: health checks and the install
//! script. They carry our security headers ([`Headers`]) and nothing else: no cookies.

use laravel::{
    axum::{
        extract::FromRequestParts,
        http::{HeaderValue, StatusCode, header, request::Parts},
        response::{IntoResponse, Response},
    },
    http::{Middleware, Next, Request},
};

use crate::state::App;

/// The app's state in a Laravel handler, once [`crate::framework::mount`] has run.
#[derive(Clone)]
pub struct Intf(pub App);

impl std::ops::Deref for Intf {
    type Target = App;

    fn deref(&self) -> &App {
        &self.0
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Intf {
    type Rejection = Response;

    async fn from_request_parts(_: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        crate::framework::state()
            .await
            .map(Self)
            .ok_or_else(|| (StatusCode::SERVICE_UNAVAILABLE, "starting").into_response())
    }
}

/// Content-Security-Policy, HSTS when on, and the other security headers.
#[derive(Clone)]
pub struct Headers {
    /// The policy, from `middleware::csp`.
    pub csp: HeaderValue,
    /// Send Strict-Transport-Security.
    pub hsts: bool,
}

impl Middleware for Headers {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<laravel::http::Response> {
        let mut response = next.run(request).await;
        crate::middleware::set_security_headers(response.headers_mut(), &self.csp, self.hsts);
        Ok(response)
    }
}

/// `GET /up`: the process answers and the database responds. For load balancers and
/// uptime checks; says nothing else about the app.
pub async fn up(Intf(app): Intf) -> Response {
    ping(&app).await
}

/// `GET /health/live`: the process answers. Never touches the database, so a slow
/// database doesn't get the process restarted.
pub async fn live() -> &'static str {
    "ok"
}

/// `GET /health/ready`: send traffic here. 503 while draining (SIGTERM) or when the
/// database doesn't answer.
pub async fn ready(Intf(app): Intf) -> Response {
    if app.is_draining() {
        return (StatusCode::SERVICE_UNAVAILABLE, "draining").into_response();
    }
    ping(&app).await
}

async fn ping(app: &App) -> Response {
    match domain::store::TeamStore::ping(&app.store).await {
        Ok(()) => "ok".into_response(),
        Err(e) => {
            tracing::error!(error = %e, "database ping");
            (StatusCode::INTERNAL_SERVER_ERROR, "the database didn't answer").into_response()
        }
    }
}

/// `GET /install.sh`: what the Add-machine command runs. Installs the agent from this
/// panel, joins, and keeps it running under systemd.
pub async fn install_script(Intf(app): Intf) -> Response {
    let script =
        include_str!("../../../resources/install.sh").replace("__SERVER__", app.cfg.app.url.trim_end_matches('/'));
    ([(header::CONTENT_TYPE, "text/x-shellscript; charset=utf-8")], script).into_response()
}
