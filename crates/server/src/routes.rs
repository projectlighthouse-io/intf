//! The route table and the layers around it.

use route::{
    Router, Routes,
    http::{Request, StatusCode},
};
use tower::{
    ServiceBuilder,
    util::{MapRequestLayer, MapResponseLayer},
};

use crate::{
    access, client_ip,
    config::SocialConfig,
    error::AppError,
    handlers,
    middleware::{self, TraceLayer},
    rate_limit::Feature,
    state::App,
    users::{User, UserStore},
};

/// Every route in one place.
pub fn register(r: &mut Router<App>) {
    use handlers::{
        access_rules, account, accounts, add_machine, join_tokens, machines, passkeys, pool_pages, pools, teams,
        terminals, two_factor,
    };

    r.get("/", handlers::home).name("home");

    // Signed-out pages. Signed-in visitors are sent home.
    r.group("", |r| {
        r.layer(auth::guest::<User>());
        r.get("/login", accounts::login_page).name("login");
        r.post("/login", two_factor::login).name("login.store");
        r.get("/two-factor", two_factor::challenge_page).name("two-factor.login");
        r.post("/two-factor/challenge", two_factor::challenge).name("two-factor.challenge");
        r.post("/login/passkey/options", passkeys::login_options).name("passkeys.login.options");
        r.post("/login/passkey", passkeys::login).name("passkeys.login");
        r.post("/two-factor/passkey/options", passkeys::second_factor_options).name("passkeys.second-factor.options");
        r.post("/two-factor/passkey", passkeys::second_factor).name("passkeys.second-factor");
        r.get("/register", accounts::register_page).name("register");
        r.post("/register", accounts::register).name("register.store");
        r.get("/forgot-password", accounts::forgot_page).name("password.request");
        r.post("/forgot-password", accounts::forgot).name("password.email");
        r.get("/reset-password/{token}", accounts::reset_page).name("password.reset");
        r.post("/reset-password", accounts::reset).name("password.update");
    });

    // The verification link works signed in or not, in any browser.
    r.get("/verify-email/{token}", accounts::verify).name("verification.verify");

    r.group("", |r| {
        r.layer(auth::require::<User>());
        r.post("/logout", accounts::logout).name("logout");
        // Pool routes find their team from the pool; making one needs a current team.
        r.group("", |r| {
            r.layer(::teams::require_current_team::<access::TeamRole>());
            r.get("/pools/create", pools::create_page).name("pools.create");
            r.post("/pools", pools::store).name("pools.store");
        });
        r.get("/verify-email", accounts::verify_notice).name("verification.notice");
        r.post("/email/verification-notification", accounts::verify_resend).name("verification.send");
        r.get("/account", account::show).name("account");
        r.patch("/account", account::update).name("account.update");
        r.get("/account/password", account::password_page).name("password.edit");
        r.post("/account/password", account::change_password).name("password.change");
        r.get("/account/confirm-password", account::confirm_page).name("password.confirm");
        r.post("/account/confirm-password", account::confirm).name("password.confirm.store");
        r.delete("/account/sessions", account::end_other_sessions).name("sessions.destroy-others");
        r.delete("/account/sessions/{session}", account::end_session).name("sessions.destroy");
        r.get("/account/tokens/create", handlers::api_tokens::create_page).name("tokens.create");
        r.post("/account/tokens", handlers::api_tokens::store).name("tokens.store");
        r.delete("/account/tokens/{token}", handlers::api_tokens::destroy).name("tokens.destroy");
        r.delete("/account/social/{provider}", handlers::social::unlink).name("social.unlink");
        r.get("/pools/{pool}", pool_pages::show).name("pools.show");
        r.get("/pools/{pool}/network", pool_pages::network).name("pools.network");
        r.get("/pools/{pool}/activity", pool_pages::activity).name("pools.activity");
        r.get("/pools/{pool}/settings", pools::settings).name("pools.settings");
        r.get("/pools/{pool}/settings/rotate-keys", pools::settings_rotate).name("pools.settings.rotate");
        r.patch("/pools/{pool}/settings", pools::update).name("pools.update");
        r.delete("/pools/{pool}", pools::destroy).name("pools.destroy");
        r.get("/pools/{pool}/updates", handlers::updates::index).name("updates.index");
        r.post("/pools/{pool}/agent-rollouts", handlers::updates::store).name("agent-rollouts.store");
        r.get("/pools/{pool}/rules", access_rules::index).name("rules.index");
        r.post("/pools/{pool}/rules", access_rules::store).name("rules.store");
        r.patch("/pools/{pool}/rules/{rule}", access_rules::update).name("rules.update");
        r.delete("/pools/{pool}/rules/{rule}", access_rules::destroy).name("rules.destroy");
        r.patch("/pools/{pool}/access-mode", access_rules::mode).name("pools.access-mode");
        r.get("/pools/{pool}/settings/alerts", handlers::alerts::index).name("alerts.index");
        r.patch("/pools/{pool}/alert-rules/{kind}", handlers::alerts::update_rule).name("alert-rules.update");
        r.post("/pools/{pool}/alert-channels", handlers::alerts::store).name("alert-channels.store");
        r.delete("/pools/{pool}/alert-channels/{channel}", handlers::alerts::destroy).name("alert-channels.destroy");
        r.post("/pools/{pool}/alert-channels/{channel}/test", handlers::alerts::test).name("alert-channels.test");
        r.get("/notifications", handlers::notifications::index).name("notifications.index");
        r.post("/notifications/read", handlers::notifications::read).name("notifications.read");
        r.get("/pools/{pool}/settings/tokens", join_tokens::index).name("tokens.index");
        r.post("/pools/{pool}/tokens", join_tokens::store).name("join-tokens.store");
        r.delete("/pools/{pool}/tokens/{token}", join_tokens::destroy).name("join-tokens.destroy");
        r.get("/pools/{pool}/machines/create", add_machine::create).name("machines.create");
        r.patch("/pools/{pool}/join-tokens/current", add_machine::update_draft).name("machines.create.draft");
        r.get("/pools/{pool}/join-attempts/{attempt}", add_machine::show).name("join-attempts.show");
        r.post("/pools/{pool}/join-attempts/{attempt}/retry", add_machine::retry).name("join-attempts.retry");
        r.delete("/pools/{pool}/join-attempts/{attempt}", add_machine::dismiss).name("join-attempts.destroy");
        let m = "/pools/{pool}/machines/{machine}";
        r.get(m, machines::show).name("machines.show");
        r.get(&format!("{m}/edit"), machines::show_edit).name("machines.edit");
        r.get(&format!("{m}/remove"), machines::show_remove).name("machines.remove");
        r.get(&format!("{m}/ping"), machines::show_ping).name("machines.ping");
        r.patch(m, machines::update).name("machines.update");
        r.delete(m, machines::destroy).name("machines.destroy");
        r.post(&format!("{m}/pings"), machines::ping).name("machines.pings.store");
        r.post(&format!("{m}/log-sources"), handlers::logs::store).name("log-sources.store");
        r.post(&format!("{m}/maintenance"), handlers::fleet::start).name("maintenance.start");
        r.delete(&format!("{m}/maintenance"), handlers::fleet::end).name("maintenance.end");
        r.post(&format!("{m}/restart-agent"), handlers::fleet::restart_agent).name("machines.restart-agent");
        r.post(&format!("{m}/reboot"), handlers::fleet::reboot).name("machines.reboot");
        r.delete(&format!("{m}/log-sources/{{source}}"), handlers::logs::destroy).name("log-sources.destroy");
        r.get(&format!("{m}/terminal"), terminals::open).name("terminals.open");
        r.get(&format!("{m}/terminal/{{session}}"), terminals::show).name("terminals.show");
        r.delete(&format!("{m}/terminal/{{session}}"), terminals::close).name("terminals.close");
        r.get(&format!("{m}/terminal/{{session}}/socket"), terminals::socket).name("terminals.socket");
        r.get("/teams/select", teams::select_page).name("teams.select");
        r.get("/teams/create", teams::create_page).name("teams.create");
        r.post("/teams", teams::store).name("teams.store");
        r.post("/teams/{team}/switch", teams::switch).name("teams.switch");
        r.get("/account/passkeys/create", passkeys::add_page).name("passkeys.create");
        r.post("/account/passkeys/options", passkeys::add_options).name("passkeys.options");
        r.post("/account/passkeys", passkeys::add).name("passkeys.store");
        r.patch("/account/passkeys/{passkey}", passkeys::rename).name("passkeys.update");
        r.delete("/account/passkeys/{passkey}", passkeys::remove).name("passkeys.destroy");
        r.post("/account/confirm-password/passkey/options", passkeys::confirm_options).name("passkeys.confirm.options");
        r.post("/account/confirm-password/passkey", passkeys::confirm).name("passkeys.confirm");
        r.get("/account/two-factor", two_factor::show).name("two-factor.show");
        r.post("/account/two-factor", two_factor::enable).name("two-factor.enable");
        r.post("/account/two-factor/confirm", two_factor::confirm).name("two-factor.confirm");
        r.delete("/account/two-factor", two_factor::disable).name("two-factor.disable");
        r.post("/account/two-factor/backup-codes", two_factor::regenerate).name("two-factor.backup-codes");
        r.delete("/account/two-factor/devices/{device}", two_factor::forget_device).name("two-factor.devices.destroy");
    });
}

/// Build the routes with every layer: client IP, request id and tracing, security
/// headers, session, CSRF and Inertia. Unmatched paths are a file under `public/`, or the
/// error page as a 404.
pub fn build(app: App) -> Result<Routes, AppError> {
    let hsts = app.cfg.server.hsts;
    let csp = middleware::csp(&app.cfg.app.url, app.cfg.server.dev_origin.as_deref());
    let csp = route::http::HeaderValue::from_str(&csp).map_err(|e| AppError::Config(format!("csp: {e}")))?;
    let headers = MapResponseLayer::new(move |res| middleware::security_headers(res, &csp, hsts));

    let trusted: std::sync::Arc<[ipnet::IpNet]> = app.cfg.server.trusted_proxies.clone().into();
    let client_ip = MapRequestLayer::new(move |req| client_ip::tag(req, &trusted));

    let mut r = Router::new();
    // First layer added is the outermost: the client IP is known before the span opens,
    // and the span covers the header layer.
    r.layer(client_ip.clone()).layer(TraceLayer).layer(headers.clone());
    page_layers(&mut r, &app)?;
    register(&mut r);
    social_routes(&mut r, &app.cfg.socialite)?;

    // Router layers don't wrap the fallback, so it gets its own copies: a file under
    // public/ (the build's assets, the agents), else a page router whose only route
    // answers 404, which the error-pages layer renders.
    let mut missing = Router::new();
    page_layers(&mut missing, &app)?;
    missing.get("/{*path}", not_found).name("not-found");
    let missing = missing.build(app.clone())?;
    // Embedded files first (a deployed binary), then public/ on disk (a dev checkout).
    let disk: DiskFiles = tower::util::BoxCloneSyncService::new(
        ServiceBuilder::new()
            .map_response(|res: route::http::Response<tower_http::services::fs::ServeFileSystemResponseBody>| {
                use http_body_util::BodyExt;
                res.map(|b| b.map_err(Into::into).boxed_unsync())
            })
            .service(tower_http::services::ServeDir::new(app.cfg.server.root.join("public")).fallback(missing)),
    );
    let files = tower::service_fn(move |req: Request<route::Body>| serve_file(disk.clone(), req));
    r.fallback(ServiceBuilder::new().layer(client_ip).layer(TraceLayer).layer(headers).service(files));
    Ok(r.build(app)?)
}

/// What every page needs, innermost last: session, CSRF, shared props, Inertia, error
/// pages, sign-in and teams.
fn page_layers(r: &mut Router<App>, app: &App) -> Result<(), AppError> {
    let secure = app.cfg.server.secure_cookies;
    let sessions = session::layer(crate::backend::Sessions::new(&app.pool), app.cfg.cookie_codec()?)
        .config(toolkit_session(&app.cfg.session, secure))
        .map_err(|e| AppError::Config(format!("session: {e}")))?;
    r.layer(sessions);
    // Every POST/PUT/PATCH/DELETE needs the token Inertia sends from the XSRF-TOKEN cookie.
    r.layer(csrf::layer::<session::Session>().secure(secure));
    r.layer(MapRequestLayer::new(crate::shared::slot));
    r.layer(pages(app)?);
    r.layer(crate::error_pages::ErrorPagesLayer);
    r.layer(auth_layer(app)?);
    r.layer(teams::layer(access::teams(&app.pool), teams::auth_user(|u: &User| u.id)));
    r.layer(crate::shared::FillLayer(app.clone()));
    Ok(())
}

/// `[session]` as the toolkit's session layer takes it, until the pages move to Laravel.
fn toolkit_session(cfg: &crate::config::SessionConfig, secure: bool) -> session::Config {
    use crate::config::SameSite;
    session::Config {
        cookie_name: cfg.cookie_name.clone(),
        lifetime: cfg.lifetime,
        same_site: match cfg.same_site {
            SameSite::Strict => session::SameSite::Strict,
            SameSite::Lax => session::SameSite::Lax,
            SameSite::None => session::SameSite::None,
        },
        secure,
    }
}

/// Inertia: the UI's root template, asset tags from Vite (its dev server while
/// `public/hot` exists, else the build), and the build's hash as the asset version, so
/// open pages reload after a deploy.
fn pages(app: &App) -> Result<inertia::InertiaLayer, AppError> {
    let root = &app.cfg.server.root;
    let entries = ["resources/js/app.ts"];
    // The build the binary carries; else whatever is on disk (a checkout without one yet).
    let vite = match crate::embedded::manifest() {
        Some(manifest) => crate::vite::Vite::from_manifest(root.join("public"), Some(manifest), &entries),
        None => crate::vite::Vite::load(root.join("public"), &entries),
    }
    .map_err(|e| AppError::Config(format!("vite: {e}")))?;
    let version = vite.manifest_hash().to_owned();
    let mut layer = inertia::layer().root_html(crate::embedded::ROOT_TEMPLATE);
    // Debug builds check page names against the sources, when they're there.
    let pages = root.join("resources/js/pages");
    if pages.is_dir() {
        layer = layer.pages_dir(&pages.to_string_lossy());
    }
    Ok(layer.version(&version).head(move || vite.tags()).share(crate::shared::read))
}

/// `public/` on disk, then the error page; boxed, which also keeps the compiler from
/// tripping over the body's error type inside `serve_file`'s future.
type DiskFiles = tower::util::BoxCloneSyncService<
    Request<route::Body>,
    route::http::Response<route::Body>,
    std::convert::Infallible,
>;

/// An embedded file, else one from `disk`. The future is boxed as `Send` by hand: left to
/// inference, the compiler can't prove it `Send` for every lifetime the router asks about.
fn serve_file(
    disk: DiskFiles,
    req: Request<route::Body>,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<route::http::Response<route::Body>, std::convert::Infallible>> + Send>,
> {
    use tower::ServiceExt;
    match embedded_file(&req) {
        Some(res) => Box::pin(std::future::ready(Ok(res))),
        None => Box::pin(disk.oneshot(req)),
    }
}

/// A file the binary carries (see `build.rs`), for `GET`/`HEAD` of `/build/…` or `/agent/…`.
fn embedded_file(req: &Request<route::Body>) -> Option<route::http::Response<route::Body>> {
    use http_body_util::BodyExt;
    if !matches!(*req.method(), route::http::Method::GET | route::http::Method::HEAD) {
        return None;
    }
    let path = req.uri().path().trim_start_matches('/');
    let bytes = crate::embedded::file(path)?;
    // Hashed build assets never change; agents and the manifest do.
    let cache = if path.starts_with("build/assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    let body = http_body_util::Full::new(hyper::body::Bytes::from_static(bytes))
        .map_err(|never| match never {})
        .boxed_unsync();
    route::http::Response::builder()
        .header(route::http::header::CONTENT_TYPE, crate::embedded::content_type(path))
        .header(route::http::header::CACHE_CONTROL, cache)
        .body(body)
        .ok()
}

/// `GET /auth/{provider}` and its callback, for each provider in `[socialite]`. None
/// configured: no routes, so the endpoints are a plain 404.
fn social_routes(r: &mut Router<App>, cfg: &SocialConfig) -> Result<(), AppError> {
    let bad = |e: socialite::ConfigError| AppError::Config(format!("socialite: {e}"));
    if let Some(github) = &cfg.github {
        let mut provider = socialite::GitHub::from_config(copy(github)).map_err(bad)?;
        // Without `user:email` GitHub won't say whether the email is verified, and an
        // unverified email can't sign anyone in.
        if github.scopes.is_none() {
            provider = provider.scopes(&["read:user", "user:email"]);
        }
        socialite::routes(r, provider, handlers::social::callback);
    }
    if let Some(google) = &cfg.google {
        socialite::routes(r, socialite::Google::from_config(copy(google)).map_err(bad)?, handlers::social::callback);
    }
    Ok(())
}

/// `ProviderConfig` isn't `Clone`; the app keeps its config, the provider gets a copy.
fn copy(c: &socialite::ProviderConfig) -> socialite::ProviderConfig {
    socialite::ProviderConfig {
        client_id: c.client_id.clone(),
        client_secret: c.client_secret.clone(),
        redirect_url: c.redirect_url.clone(),
        scopes: c.scopes.clone(),
        base_url: c.base_url.clone(),
    }
}

/// Who is signed in: session, "remember me" cookie, email verification, and login
/// throttling from `[rate_limits] login`.
fn auth_layer(app: &App) -> Result<auth::AuthLayer<UserStore>, AppError> {
    let mut layer = auth::layer(UserStore { pool: app.pool.clone() })
        .secure(app.cfg.server.secure_cookies)
        .remember(app.cfg.cookie_codec()?)
        .verification();
    if let Some(limiter) = app.limits.standalone(Feature::Login) {
        layer = layer.throttle(limiter);
    }
    Ok(layer)
}

/// A page that doesn't exist: a bare 404 for the error-pages layer to render.
async fn not_found(_: route::Cx<App>) -> Result<StatusCode, AppError> {
    Ok(StatusCode::NOT_FOUND)
}
