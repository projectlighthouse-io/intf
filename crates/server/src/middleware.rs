//! Layers wrapped around every request: request id and tracing span, security headers.

use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    task::{Context, Poll},
    time::Instant,
};

use route::{
    Body,
    http::{HeaderMap, HeaderName, HeaderValue, Request, Response, header},
};
use tower::{Layer, Service};
use tracing::Instrument;

use crate::client_ip::ClientIp;

/// Header carrying the request id in and out.
pub const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// The id of the current request, in request extensions for handlers that need it.
#[derive(Debug, Clone)]
pub struct RequestId(pub HeaderValue);

/// Give each request an id, run it inside a `request` span and log one line when it
/// finishes. A well-formed incoming `x-request-id` (from a proxy) is kept so logs join
/// up; anything else is replaced. Only the path is logged: query strings can hold tokens.
#[derive(Debug, Clone, Copy, Default)]
pub struct TraceLayer;

impl<S> Layer<S> for TraceLayer {
    type Service = Trace<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Trace { inner }
    }
}

/// Service made by [`TraceLayer`].
#[derive(Debug, Clone)]
pub struct Trace<S> {
    inner: S,
}

// Generic over the request body (like `throttle::layer`): naming `route::Body` here
// trips a higher-ranked `Send` error on its boxed error type.
impl<S, B> Service<Request<B>> for Trace<S>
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

    fn call(&mut self, mut req: Request<B>) -> Self::Future {
        let id = req
            .headers()
            .get(&REQUEST_ID)
            .filter(|v| is_valid_id(v))
            .cloned()
            .unwrap_or_else(new_id);
        req.headers_mut().insert(REQUEST_ID, id.clone());
        req.extensions_mut().insert(RequestId(id.clone()));

        let client_ip = req.extensions().get::<ClientIp>().map(|c| c.0);
        let span = tracing::info_span!(
            "request",
            method = %req.method(),
            path = %req.uri().path(),
            request_id = id.to_str().unwrap_or_default(),
            client_ip = client_ip.map(tracing::field::display),
        );
        let start = Instant::now();
        let fut = span.in_scope(|| self.inner.call(req));

        Box::pin(
            async move {
                let Ok(mut res) = fut.await;
                let status = res.status().as_u16();
                let latency_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
                tracing::info!(status, latency_ms, "response");
                res.headers_mut().insert(REQUEST_ID, id);
                Ok(res)
            }
            .instrument(span),
        )
    }
}

/// 1 to 64 of `[A-Za-z0-9._-]`: safe to echo and to log.
fn is_valid_id(v: &HeaderValue) -> bool {
    let b = v.as_bytes();
    (1..=64).contains(&b.len()) && b.iter().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(c))
}

fn new_id() -> HeaderValue {
    let id = uuid::Uuid::now_v7().simple().to_string();
    HeaderValue::from_str(&id).unwrap_or_else(|_| HeaderValue::from_static("invalid"))
}

/// Content-Security-Policy for server-rendered pages. Tightened further in floor 7
/// once the frontend's needs are known.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; \
frame-ancestors 'none'";

/// One year, subdomains included.
const HSTS: &str = "max-age=31536000; includeSubDomains";

/// Add the security headers to a response, keeping any a handler set itself.
/// `hsts` only when served over HTTPS (see `server.hsts`).
pub fn security_headers(mut res: Response<Body>, hsts: bool) -> Response<Body> {
    let h: &mut HeaderMap = res.headers_mut();
    let mut set = |name: HeaderName, value: &'static str| {
        h.entry(name).or_insert(HeaderValue::from_static(value));
    };
    set(header::CONTENT_SECURITY_POLICY, CSP);
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(header::X_FRAME_OPTIONS, "DENY");
    set(header::REFERRER_POLICY, "strict-origin-when-cross-origin");
    set(HeaderName::from_static("cross-origin-opener-policy"), "same-origin");
    set(
        HeaderName::from_static("permissions-policy"),
        "camera=(), microphone=(), geolocation=(), payment=()",
    );
    if hsts {
        set(header::STRICT_TRANSPORT_SECURITY, HSTS);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_ids_from_outside_are_checked() {
        assert!(is_valid_id(&HeaderValue::from_static("abc-123_x.y")));
        assert!(!is_valid_id(&HeaderValue::from_static("")));
        assert!(!is_valid_id(&HeaderValue::from_static("has space")));
        assert!(!is_valid_id(&HeaderValue::from_str(&"a".repeat(65)).expect("ascii")));
        assert!(is_valid_id(&new_id()));
    }
}
