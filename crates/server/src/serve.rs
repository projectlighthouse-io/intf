//! The HTTP server: the application's router (see [`crate::framework`]), served with HTTP
//! upgrades, which agent WebSockets need.

use std::{convert::Infallible, future::Future, io, net::SocketAddr, time::Duration};

use hyper::body::Incoming;
use hyper_util::{
    rt::{TokioExecutor, TokioIo},
    server::{conn::auto, graceful::GracefulShutdown},
};
use laravel::axum::{self, body::Body};
use route::{ClientAddr, http::Request};
use tokio::net::{TcpListener, TcpStream};
use tower::ServiceExt;

/// Serve `router` on `listener` until `stop` resolves, then stop accepting and give open
/// requests up to `grace` to finish. Upgraded connections (WebSockets) are closed by
/// their own handlers when the app drains.
pub async fn serve(
    listener: TcpListener,
    router: axum::Router,
    stop: impl Future<Output = ()>,
    grace: Duration,
) -> io::Result<()> {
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
