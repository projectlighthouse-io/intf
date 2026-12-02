//! WebSockets as a handler input: check the upgrade request, answer `101`, then run a
//! task with the socket once hyper hands the connection over.

use std::{future::Future, sync::Arc};

use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use route::{
    Body, FromRequestParts, IntoResponse,
    http::{HeaderMap, HeaderValue, Response, StatusCode, header, request::Parts},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        handshake::derive_accept_key,
        protocol::{Role, WebSocketConfig},
    },
};

/// The socket a handler gets.
pub type WebSocket = WebSocketStream<TokioIo<hyper::upgrade::Upgraded>>;

/// Largest message accepted. Agent messages are small; a peer sending megabytes is broken
/// or hostile.
const MAX_MESSAGE: usize = 64 * 1024;

/// A valid WebSocket upgrade request. Anything else is a 400 (426 without the upgrade).
pub struct WebSocketUpgrade {
    key: HeaderValue,
    origin: Option<String>,
    on_upgrade: OnUpgrade,
}

impl WebSocketUpgrade {
    /// The `Origin` header: which site's page opened the socket. Browsers always send it;
    /// agents don't.
    pub fn origin(&self) -> Option<&str> {
        self.origin.as_deref()
    }

    /// Answer `101 Switching Protocols` and run `task` with the socket.
    pub fn on_upgrade<F, Fut>(self, task: F) -> Response<Body>
    where
        F: FnOnce(WebSocket) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let accept = derive_accept_key(self.key.as_bytes());
        // Shares the Laravel context of the request that opened it; the socket outlives it.
        laravel::task::spawn(async move {
            match self.on_upgrade.await {
                Ok(upgraded) => {
                    let mut config = WebSocketConfig::default();
                    config.max_message_size = Some(MAX_MESSAGE);
                    config.max_frame_size = Some(MAX_MESSAGE);
                    let socket =
                        WebSocketStream::from_raw_socket(TokioIo::new(upgraded), Role::Server, Some(config)).await;
                    task(socket).await;
                }
                Err(e) => tracing::debug!(error = %e, "websocket upgrade"),
            }
        });
        let mut res = StatusCode::SWITCHING_PROTOCOLS.into_response();
        let h = res.headers_mut();
        h.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        h.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
        if let Ok(v) = HeaderValue::from_str(&accept) {
            h.insert(header::SEC_WEBSOCKET_ACCEPT, v);
        }
        res
    }
}

fn has_token(headers: &HeaderMap, name: header::HeaderName, token: &str) -> bool {
    headers
        .get_all(name)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|t| t.trim().eq_ignore_ascii_case(token))
}

impl<S: Send + Sync> FromRequestParts<S> for WebSocketUpgrade {
    async fn from_request_parts(parts: &mut Parts, _: &Arc<S>) -> Result<Self, Response<Body>> {
        let h = &parts.headers;
        let upgrade = has_token(h, header::CONNECTION, "upgrade") && has_token(h, header::UPGRADE, "websocket");
        if !upgrade {
            return Err((StatusCode::UPGRADE_REQUIRED, "websocket only").into_response());
        }
        if h.get(header::SEC_WEBSOCKET_VERSION).is_none_or(|v| v != "13") {
            return Err((StatusCode::BAD_REQUEST, "websocket version 13 only").into_response());
        }
        let key = h.get(header::SEC_WEBSOCKET_KEY).cloned().ok_or_else(|| StatusCode::BAD_REQUEST.into_response())?;
        let on_upgrade = parts.extensions.remove::<OnUpgrade>().ok_or_else(|| {
            tracing::error!("no OnUpgrade on the request; is the server built with upgrades?");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        })?;
        let origin = h.get(header::ORIGIN).and_then(|o| o.to_str().ok()).map(str::to_owned);
        Ok(Self { key, origin, on_upgrade })
    }
}

/// The same, in a Laravel handler.
impl laravel::axum::extract::FromRequestParts<()> for WebSocketUpgrade {
    type Rejection = laravel::axum::response::Response;

    async fn from_request_parts(parts: &mut Parts, (): &()) -> Result<Self, Self::Rejection> {
        <Self as FromRequestParts<()>>::from_request_parts(parts, &Arc::new(()))
            .await
            .map_err(crate::edge::axum_response)
    }
}

impl<S: Send + Sync> route::FromRequest<S> for WebSocketUpgrade {
    fn from_request(
        req: route::http::Request<Body>,
        state: &Arc<S>,
    ) -> impl Future<Output = Result<Self, Response<Body>>> + Send {
        route::from_parts(req, state)
    }
}
