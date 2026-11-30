//! The HTTP server: the toolkit's `route::serve`, plus HTTP upgrades, which agent
//! WebSockets need (`route::serve` builds connections without them).

use std::{convert::Infallible, io, net::SocketAddr, time::Duration};

use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper_util::{
    rt::{TokioExecutor, TokioIo},
    server::conn::auto,
};
use route::{BoxError, ClientAddr, Routes, http::Request};
use tokio::net::{TcpListener, TcpStream};

/// Serve `routes` on `listener` until the process stops.
pub async fn serve(listener: TcpListener, routes: Routes) -> io::Result<()> {
    loop {
        let (stream, addr) = accept(&listener).await;
        let routes = routes.clone();
        tokio::spawn(async move {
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
            let builder = auto::Builder::new(TokioExecutor::new());
            if let Err(e) = builder.serve_connection_with_upgrades(TokioIo::new(stream), svc).await {
                tracing::debug!(error = %e, "connection");
            }
        });
    }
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
