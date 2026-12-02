//! Inertia on Laravel, as the toolkit's layer did it for intf: the root template
//! (`resources/views/app.html`, embedded) with the Vite tags, the build's manifest hash as the
//! asset version, the shared props of [`crate::shared`], and `errors/show` for error pages.
//!
//! Page objects are Inertia's `{component, props, url, version}` (plus the protocol's optional
//! keys), the same shape the toolkit sent; the first visit embeds it in
//! `<script data-page="app" type="application/json">` before `<div id="app">`, as before.
//!
//! Error pages: Laravel's `error_page` gives the page one `error: {status, message}` prop, not
//! the props `errors/show` takes, so [`error_pages`] renders them from the error handler
//! instead (`Errors::respond`), for 403, 404 and 500 errors on Inertia routes that don't want
//! JSON. Handlers turn people away with `laravel::abort!(404)` or an `Err`, not a bare status.

use std::sync::Arc;

use laravel::{
    axum::http::StatusCode,
    errors::Errors,
    http::Request,
    inertia::{self, Props, RootPage},
    view::Html,
};
use tokio::sync::OnceCell;

use crate::{error::AppError, guard::AuthUser, vite::Vite};

/// The shared props, in order. `palette` and `notifications` come only on a partial reload
/// that asks for them.
const SHARED: [&str; 7] = ["commit", "panel_host", "user", "team", "unread_notifications", "features", "pools"];
const ON_REQUEST: [&str; 2] = ["palette", "notifications"];

/// intf's Inertia middleware. Build with [`Pages::new`].
#[derive(Clone)]
pub struct Pages {
    vite: Arc<Vite>,
    version: String,
}

impl Pages {
    /// The build the binary carries, else whatever `public/` holds (a checkout).
    ///
    /// # Errors
    /// A manifest that can't be read.
    pub fn new(root: &std::path::Path) -> Result<Self, AppError> {
        let entries = ["resources/js/app.ts"];
        let vite = match crate::embedded::manifest() {
            Some(manifest) => Vite::from_manifest(root.join("public"), Some(manifest), &entries),
            None => Vite::load(root.join("public"), &entries),
        }
        .map_err(|e| AppError::Config(format!("vite: {e}")))?;
        let version = vite.manifest_hash().to_owned();
        Ok(Self { vite: Arc::new(vite), version })
    }
}

impl inertia::Middleware for Pages {
    fn root_view(&self, page: &RootPage<'_>) -> laravel::Result<Html> {
        let head = format!("{}\n    {}", page.head().into_string(), self.vite.tags());
        let html = crate::embedded::ROOT_TEMPLATE
            .replace("{{ head }}", head.trim())
            .replace("{{ inertia }}", &unescape_slashes(&page.body().into_string()));
        Ok(Html::raw(html))
    }

    fn version(&self) -> Option<String> {
        Some(self.version.clone())
    }

    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        // Who is signed in is known now; the rest is worked out once, when a page renders.
        let user = request.user::<AuthUser>().await?;
        let session = request.session().ok().cloned();
        let partial = request.header("x-inertia-partial-data").map(str::to_owned);
        let shared: Arc<OnceCell<serde_json::Value>> = Arc::default();
        let prop = move |key: &'static str| {
            let (shared, user, session, partial) = (shared.clone(), user.clone(), session.clone(), partial.clone());
            move || async move {
                let all = shared.get_or_init(|| collect(user, session, partial)).await;
                all.get(key).cloned().unwrap_or(serde_json::Value::Null)
            }
        };
        let mut props = Props::new();
        for key in SHARED {
            props.insert(key, inertia::lazy(prop(key)));
        }
        for key in ON_REQUEST {
            props.insert(key, inertia::optional(prop(key)));
        }
        Ok(props)
    }
}

/// Laravel writes `/` as `\/` in the embedded page JSON; the toolkit didn't. `<` is escaped
/// (`\u003c`), so a plain `/` can't close the script: write it plain again, leaving every other
/// escape (`\\` too) as it is.
fn unescape_slashes(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut chars = html.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('/') => out.push('/'),
            Some(next) => {
                out.push(c);
                out.push(next);
            }
            None => out.push(c),
        }
    }
    out
}

async fn collect(
    user: Option<AuthUser>,
    session: Option<laravel::session::Session>,
    partial: Option<String>,
) -> serde_json::Value {
    let Some(app) = crate::framework::state().await else { return serde_json::json!({}) };
    let team = match (&user, session) {
        (Some(user), Some(session)) => {
            identity::teams::current(&app.pool, &crate::web::WebSession(session), user.id).await.ok().flatten()
        }
        _ => None,
    };
    let team = team.as_ref().map(crate::shared::SharedTeamOf::from);
    crate::shared::props(&app, user.map(|u| u.user), team, partial.as_deref()).await
}

/// Render 403, 404 and 500 errors as `errors/show` (see the module docs). Add to the app's
/// error handling with `with_errors`.
pub fn error_pages(errors: &mut Errors) {
    errors.respond(|response, _error, request| {
        let status = response.status();
        // A guest where a user is needed: pages go to the login page (as the toolkit did, a
        // `303` to the path); JSON clients keep the `401`.
        if status == StatusCode::UNAUTHORIZED && !crate::web::wants_json(request.headers()) {
            return laravel::http::IntoResponse::into_response(crate::web::see_other("/login"));
        }
        let shown = matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND | StatusCode::INTERNAL_SERVER_ERROR);
        let Some(inertia) = request.inertia().filter(|_| shown && !request.expects_json()) else {
            return response;
        };
        let props = crate::error_pages::props(
            status,
            format!("{} {}", request.method(), request.uri().path()),
            request.id().map(str::to_owned),
        );
        laravel::http::IntoResponse::into_response(inertia.render("errors/show", props).with_status(status))
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn writes_slashes_plain_and_keeps_other_escapes() {
        assert_eq!(super::unescape_slashes(r#"{"a":"auth\/login"}"#), r#"{"a":"auth/login"}"#);
        assert_eq!(super::unescape_slashes(r#""a\\/b <""#), r#""a\\/b <""#);
        assert_eq!(super::unescape_slashes(r"end\"), r"end\");
    }
}
