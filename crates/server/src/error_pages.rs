//! A bare 403, 404 or 500 from a handler becomes the UI's error page (`errors/show`), with
//! the same status. Goes inside the Inertia layer, which renders it.

use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};

use domain::time::{Rfc3339, Timestamp};
use route::{
    Body, IntoResponse,
    http::{Request, Response, StatusCode},
};
use serde::Serialize;
use tower::{Layer, Service};

use crate::middleware::RequestId;

/// Where "back" goes.
#[derive(Serialize)]
struct Back {
    label: &'static str,
    href: &'static str,
}

/// Props for `errors/show`.
#[derive(Serialize)]
struct ErrorPage {
    status: u16,
    request: String,
    back: Option<Back>,
    /// For server errors: what to quote to whoever runs the panel.
    request_id: Option<String>,
    version: &'static str,
    at: Rfc3339,
}

/// The `errors/show` props for `status` on `request` (`"GET /path"`), with the request id a
/// server error shows.
pub fn props(status: StatusCode, request: String, id: Option<String>) -> serde_json::Value {
    let page = ErrorPage {
        status: status.as_u16(),
        request,
        back: (status != StatusCode::INTERNAL_SERVER_ERROR).then_some(Back { label: "Back to your pools", href: "/" }),
        request_id: (status == StatusCode::INTERNAL_SERVER_ERROR).then_some(id).flatten(),
        version: env!("CARGO_PKG_VERSION"),
        at: Rfc3339(Timestamp::now()),
    };
    serde_json::to_value(page).unwrap_or_else(|_| serde_json::json!({ "status": status.as_u16() }))
}

/// See the module docs.
#[derive(Clone, Copy, Default)]
pub struct ErrorPagesLayer;

impl<S> Layer<S> for ErrorPagesLayer {
    type Service = ErrorPages<S>;

    fn layer(&self, inner: S) -> Self::Service {
        ErrorPages { inner }
    }
}

/// Service made by [`ErrorPagesLayer`].
#[derive(Clone)]
pub struct ErrorPages<S> {
    inner: S,
}

impl<S, B> Service<Request<B>> for ErrorPages<S>
where
    S: Service<Request<B>, Response = Response<Body>, Error = Infallible> + Send,
    S::Future: Send + 'static,
{
    type Response = Response<Body>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response<Body>, Infallible>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request<B>) -> Self::Future {
        let request = format!("{} {}", req.method(), req.uri().path());
        let id = req.extensions().get::<RequestId>().and_then(|r| r.0.to_str().ok().map(str::to_owned));
        let fut = self.inner.call(req);
        Box::pin(async move {
            let res = fut.await?;
            let status = res.status();
            // Only bare errors: a JSON body (validation, API clients) or a page stays as it is.
            let bare = !res
                .headers()
                .get(route::http::header::CONTENT_TYPE)
                .is_some_and(|c| c.as_bytes().starts_with(b"application/json"));
            if !(bare
                && matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND | StatusCode::INTERNAL_SERVER_ERROR))
            {
                return Ok(res);
            }
            let mut rendered = inertia::render("errors/show", props(status, request, id)).into_response();
            *rendered.status_mut() = status;
            Ok(rendered)
        })
    }
}
