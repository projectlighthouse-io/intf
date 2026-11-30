//! The HTTP server: the toolkit's `route::serve`, plus HTTP upgrades, which agent
//! WebSockets need (`route::serve` builds connections without them).

use std::{convert::Infallible, future::Future, io, net::SocketAddr, time::Duration};

use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper_util::{
    rt::{TokioExecutor, TokioIo},
    server::{conn::auto, graceful::GracefulShutdown},
};
use route::{BoxError, ClientAddr, Routes, http::Request};
use tokio::net::{TcpListener, TcpStream};

/// Serve `routes` on `listener` until `stop` resolves, then stop accepting and give open
/// requests up to `grace` to finish. Upgraded connections (WebSockets) are closed by
/// their own handlers when the app drains.
pub async fn serve(
    listener: TcpListener,
    routes: Routes,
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
        let routes = routes.clone();
        let svc = hyper::service::service_fn(move |req: Request<Incoming>| {
            let routes = routes.clone();
            async move {
                // The body is boxed; the extensions (where hyper keeps the pending
                // upgrade) come along.
                let mut req = req.map(|b| b.map_err(|e| Box::new(e) as BoxError).boxed_unsync());
                req.extensions_mut().insert(ClientAddr(addr));
                Ok::<_, Infallible>(routes.handle(req).await)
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
