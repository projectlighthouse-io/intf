//! The route table: every page and form, on Laravel's router in the `web` group (cookies, the
//! session, CSRF, the toolkit sign-in carry-over and Inertia; see [`crate::web`]). Health
//! checks, the installer and the agent sockets are registered without a group in
//! [`crate::framework`].

use std::sync::Arc;

use laravel::{
    auth::Authenticate,
    http::middleware::{LimitBody, LimitUploads, Timeout},
    routing::Router,
};

use crate::{current_team::RequireCurrentTeam, handlers, social::Provider, web::RedirectIfSignedIn};

/// Every page and form. `providers` are the sign-in providers set in `[socialite]`: each gets
/// `GET /auth/{name}` and its callback; none configured, those paths are a plain 404.
pub fn register(route: &mut Router, providers: &[Arc<Provider>]) {
    use handlers::{
        access_rules, account, accounts, add_machine, join_tokens, machines, passkeys, pool_pages, pools, teams,
        terminals, two_factor,
    };

    route.get("/", handlers::home);

    // Signed-out pages. Signed-in visitors are sent home.
    route.middleware(RedirectIfSignedIn).group(|route| {
        route.get("/login", accounts::login_page);
        route.post("/login", two_factor::login);
        route.get("/two-factor", two_factor::challenge_page);
        route.post("/two-factor/challenge", two_factor::challenge);
        route.post("/login/passkey/options", passkeys::login_options);
        route.post("/login/passkey", passkeys::login);
        route.post("/two-factor/passkey/options", passkeys::second_factor_options);
        route.post("/two-factor/passkey", passkeys::second_factor);
        route.get("/register", accounts::register_page);
        route.post("/register", accounts::register);
        route.get("/forgot-password", accounts::forgot_page);
        route.post("/forgot-password", accounts::forgot);
        route.get("/reset-password/{token}", accounts::reset_page);
        route.post("/reset-password", accounts::reset);
    });

    // The verification link works signed in or not, in any browser.
    route.get("/verify-email/{token}", accounts::verify);

    route.middleware(Authenticate).group(|route| {
        route.post("/logout", accounts::logout);
        // Pool routes find their team from the pool; making one needs a current team.
        route.middleware(RequireCurrentTeam).group(|route| {
            route.get("/pools/create", pools::create_page);
            route.post("/pools", pools::store);
        });
        route.get("/verify-email", accounts::verify_notice);
        route.post("/email/verification-notification", accounts::verify_resend);
        route.get("/account", account::show);
        route.patch("/account", account::update);
        route.get("/account/password", account::password_page);
        route.post("/account/password", account::change_password);
        route.get("/account/confirm-password", account::confirm_page);
        route.post("/account/confirm-password", account::confirm);
        route.delete("/account/sessions", account::end_other_sessions);
        route.delete("/account/sessions/{session}", account::end_session);
        route.get("/account/tokens/create", handlers::api_tokens::create_page);
        route.post("/account/tokens", handlers::api_tokens::store);
        route.delete("/account/tokens/{token}", handlers::api_tokens::destroy);
        route.delete("/account/social/{provider}", handlers::social::unlink);
        route.get("/pools/{pool}", pool_pages::show);
        route.get("/pools/{pool}/network", pool_pages::network);
        route.get("/pools/{pool}/activity", pool_pages::activity);
        route.get("/pools/{pool}/settings", pools::settings);
        route.get("/pools/{pool}/settings/rotate-keys", pools::settings_rotate);
        route.patch("/pools/{pool}/settings", pools::update);
        route.delete("/pools/{pool}", pools::destroy);
        route.get("/pools/{pool}/updates", handlers::updates::index);
        route.post("/pools/{pool}/agent-rollouts", handlers::updates::store);
        route.get("/pools/{pool}/rules", access_rules::index);
        route.post("/pools/{pool}/rules", access_rules::store);
        route.patch("/pools/{pool}/rules/{rule}", access_rules::update);
        route.delete("/pools/{pool}/rules/{rule}", access_rules::destroy);
        route.patch("/pools/{pool}/access-mode", access_rules::mode);
        route.get("/pools/{pool}/settings/alerts", handlers::alerts::index);
        route.patch("/pools/{pool}/alert-rules/{kind}", handlers::alerts::update_rule);
        route.post("/pools/{pool}/alert-channels", handlers::alerts::store);
        route.delete("/pools/{pool}/alert-channels/{channel}", handlers::alerts::destroy);
        route.post("/pools/{pool}/alert-channels/{channel}/test", handlers::alerts::test);
        route.get("/notifications", handlers::notifications::index);
        route.post("/notifications/read", handlers::notifications::read);
        route.get("/pools/{pool}/settings/tokens", join_tokens::index);
        route.post("/pools/{pool}/tokens", join_tokens::store);
        route.delete("/pools/{pool}/tokens/{token}", join_tokens::destroy);
        route.get("/pools/{pool}/machines/create", add_machine::create);
        route.patch("/pools/{pool}/join-tokens/current", add_machine::update_draft);
        route.get("/pools/{pool}/join-attempts/{attempt}", add_machine::show);
        route.post("/pools/{pool}/join-attempts/{attempt}/retry", add_machine::retry);
        route.delete("/pools/{pool}/join-attempts/{attempt}", add_machine::dismiss);
        let m = "/pools/{pool}/machines/{machine}";
        route.get(m, machines::show);
        route.get(&format!("{m}/edit"), machines::show_edit);
        route.get(&format!("{m}/remove"), machines::show_remove);
        route.get(&format!("{m}/ping"), machines::show_ping);
        route.patch(m, machines::update);
        route.delete(m, machines::destroy);
        route.post(&format!("{m}/pings"), machines::ping);
        route.post(&format!("{m}/log-sources"), handlers::logs::store);
        route.post(&format!("{m}/maintenance"), handlers::fleet::start);
        route.delete(&format!("{m}/maintenance"), handlers::fleet::end);
        route.post(&format!("{m}/restart-agent"), handlers::fleet::restart_agent);
        route.post(&format!("{m}/reboot"), handlers::fleet::reboot);
        route.delete(&format!("{m}/log-sources/{{source}}"), handlers::logs::destroy);
        route.get(&format!("{m}/terminal"), terminals::open);
        route.get(&format!("{m}/terminal/{{session}}"), terminals::show);
        route.delete(&format!("{m}/terminal/{{session}}"), terminals::close);
        // A WebSocket that outlives any request timeout.
        route
            .get(&format!("{m}/terminal/{{session}}/socket"), terminals::socket)
            .middleware(LimitBody::none())
            .middleware(LimitUploads::none())
            .middleware(Timeout::none());
        route.get("/teams/select", teams::select_page);
        route.get("/teams/create", teams::create_page);
        route.post("/teams", teams::store);
        route.post("/teams/{team}/switch", teams::switch);
        route.get("/account/passkeys/create", passkeys::add_page);
        route.post("/account/passkeys/options", passkeys::add_options);
        route.post("/account/passkeys", passkeys::add);
        route.patch("/account/passkeys/{passkey}", passkeys::rename);
        route.delete("/account/passkeys/{passkey}", passkeys::remove);
        route.post("/account/confirm-password/passkey/options", passkeys::confirm_options);
        route.post("/account/confirm-password/passkey", passkeys::confirm);
        route.get("/account/two-factor", two_factor::show);
        route.post("/account/two-factor", two_factor::enable);
        route.post("/account/two-factor/confirm", two_factor::confirm);
        route.delete("/account/two-factor", two_factor::disable);
        route.post("/account/two-factor/backup-codes", two_factor::regenerate);
        route.delete("/account/two-factor/devices/{device}", two_factor::forget_device);
    });

    for provider in providers {
        let name = provider.name();
        let p = provider.clone();
        route.get(&format!("/auth/{name}"), move |session: laravel::session::Session| {
            let p = p.clone();
            async move { handlers::to(p.authorize_url(&session)) }
        });
        let p = provider.clone();
        route.get(&format!("/auth/{name}/callback"), move |social: handlers::social::Arrival| {
            let p = p.clone();
            async move { handlers::social::callback(p, social).await }
        });
    }

    // Anything else: a file the binary carries or one under public/, else the error page.
    route.fallback(handlers::files::serve);
}
