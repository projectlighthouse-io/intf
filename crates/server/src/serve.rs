//! The HTTP server: Laravel for Rust's router in front of our `route::Routes`, served with
//! HTTP upgrades, which agent WebSockets need.
//!
//! During the migration Laravel owns the outer router and every request falls through to
//! `Routes` unchanged; routes move into Laravel's router one toolkit crate at a time.

use std::{convert::Infallible, future::Future, io, net::SocketAddr, time::Duration};

use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper_util::{
    rt::{TokioExecutor, TokioIo},
    server::{conn::auto, graceful::GracefulShutdown},
};
use laravel::{
    Application,
    axum::{self, body::Body},
    http::middleware::{
        ConvertEmptyStringsToNull, HandleCors, LimitBody, LimitUploads, SecurityHeaders, SpoofMethods, Timeout,
        TrimStrings, TrustHosts,
    },
};
use route::{BoxError, ClientAddr, Routes, http::Request};
use tokio::net::{TcpListener, TcpStream};
use tower::ServiceExt;

/// Laravel's router, booted, with `routes` as its fallback. Laravel's default global
/// middleware rewrite bodies (trimming, empty strings to null, `_method`), reject hosts other
/// than `APP_URL` (agents dial by IP) and add headers, and its limits cap bodies at 2 MB and
/// handlers at 30 s (agent sockets, log streams, restores): all off, so `routes` sees exactly
/// what it saw before. Each comes back as its toolkit counterpart is swapped out.
pub async fn laravel(routes: Routes) -> io::Result<axum::Router> {
    // Laravel reads only what we hand it, not the process env or `.env`: some names mean other
    // things to it (`LOG_FORMAT=pretty` is ours; Laravel knows `text|json`). The `configured`
    // swap moves our settings onto Laravel's names.
    let env = std::env::var("APP_ENV").ok().map(|v| ("APP_ENV", v));
    let app = Application::configure()
        .replace_env(laravel::config::Env::from_iter(env))
        .with_middleware(|m, _| {
            m.remove::<SecurityHeaders>()
                .remove::<TrustHosts>()
                .remove::<HandleCors>()
                .remove::<SpoofMethods>()
                .remove::<TrimStrings>()
                .remove::<ConvertEmptyStringsToNull>();
        })
        .with_routing(move |routing, _| {
            routing.routes(move |route| {
                route
                    .fallback(move |req: axum::extract::Request| forward(routes.clone(), req))
                    .middleware(LimitBody::none())
                    .middleware(LimitUploads::none())
                    .middleware(Timeout::none());
            });
        })
        .try_create()
        .map_err(io::Error::other)?;
    app.boot().await.map_err(|e| io::Error::other(e.to_string()))?;
    Ok(app.into_router())
}

/// Hand a request Laravel didn't route to the toolkit router.
async fn forward(routes: Routes, req: axum::extract::Request) -> axum::response::Response {
    let req = req.map(|b| b.map_err(|e| Box::new(e) as BoxError).boxed_unsync());
    routes.handle(req).await.map(Body::new)
}

/// Serve `routes` on `listener` until `stop` resolves, then stop accepting and give open
/// requests up to `grace` to finish. Upgraded connections (WebSockets) are closed by
/// their own handlers when the app drains.
pub async fn serve(
    listener: TcpListener,
    routes: Routes,
    stop: impl Future<Output = ()>,
    grace: Duration,
) -> io::Result<()> {
    let router = laravel(routes).await?;
    let graceful = GracefulShutdown::new();
    tokio::pin!(stop);
    loop {
        let (stream, addr) = tokio::select! {
            conn = accept(&listener) => conn,
            () = &mut stop => break,
        };
        let router = router.clone();
        let svc = hyper::service::service_fn(move |req: Request<Incoming>| {
            let router = router.clone();
            async move {
                // The extensions (where hyper keeps the pending upgrade) come along.
                let mut req = req.map(Body::new);
                req.extensions_mut().insert(ClientAddr(addr));
                req.extensions_mut().insert(axum::extract::ConnectInfo(addr));
                Ok::<_, Infallible>(router.oneshot(req).await.unwrap_or_else(|e| match e {}))
            }
        });
        let conn = auto::Builder::new(TokioExecutor::new())
            .serve_connection_with_upgrades(TokioIo::new(stream), svc)
            .into_owned();
        let conn = graceful.watch(conn);
        tokio::spawn(async move {
            if let Err(e) = conn.await {
                tracing::debug!(error = %e, "connection");
            }
        });
    }
    drop(listener);
    tracing::info!(grace_s = grace.as_secs(), "draining");
    tokio::select! {
        () = graceful.shutdown() => tracing::info!("drained"),
        () = tokio::time::sleep(grace) => tracing::warn!("open requests still running after the grace period; stopping"),
    }
    Ok(())
}

/// The next connection, riding out errors the way hyper's examples do.
async fn accept(listener: &TcpListener) -> (TcpStream, SocketAddr) {
    loop {
        match listener.accept().await {
            Ok(conn) => return conn,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionRefused
                        | io::ErrorKind::ConnectionAborted
                        | io::ErrorKind::ConnectionReset
                ) => {}
            // Usually out of file descriptors: wait for some to close instead of spinning.
            Err(e) => {
                tracing::error!(error = %e, "accept");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}
