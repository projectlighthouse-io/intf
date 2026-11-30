//! Commands the binary runs (`intf <command>`).

use command::Commands;
use route::Routes;

use crate::{error::AppError, state::App};

/// Every command the binary runs. `serve` runs when none is given.
pub fn register(routes: &Routes, sessions: crate::backend::Sessions) -> Commands<App> {
    Commands::new()
        .default("serve", serve(routes.clone()))
        .add("route:list", route::command::list(routes))
        .add("config:show", crate::config::show)
        .add("migrate", migrate)
        .add("session:prune", session::command::prune(sessions))
}

/// Arguments for `serve`. The address comes from `server.addr`.
#[derive(clap::Args)]
pub struct ServeArgs {}

/// `serve`: listen on `server.addr` and serve the routes until the process stops.
fn serve(routes: Routes) -> impl AsyncFnOnce(&App, ServeArgs) -> Result<(), AppError> {
    async move |app: &App, _: ServeArgs| {
        // New code on an old schema fails in odd places (a missing column mid-heartbeat): refuse.
        let pending = crate::database::pending(&app.pool).await?;
        if pending > 0 {
            return Err(AppError::Config(format!(
                "the database is {pending} migration(s) behind this build: run `intf migrate` first"
            )));
        }
        // SQLite allows one panel per file: hold its lock for as long as this process serves.
        let _lock = crate::database::lock(&app.cfg.database)?;
        let addr = app.cfg.server.addr;
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .map_err(|e| AppError::Config(format!("server.addr {addr}: {e}")))?;
        tracing::info!(%addr, "listening");
        tokio::spawn(crate::agents::watch::run(app.clone()));
        let stop = {
            let app = app.clone();
            async move {
                stop_signal().await;
                tracing::info!("stop signal: draining");
                app.drain();
            }
        };
        crate::serve::serve(listener, routes, stop, app.cfg.server.drain_grace)
            .await
            .map_err(|e| AppError::Config(format!("serve: {e}")))
    }
}

/// SIGTERM (what platforms and systemd send) or Ctrl-C.
async fn stop_signal() {
    #[cfg(unix)]
    {
        let mut term = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, "can't listen for SIGTERM; Ctrl-C only");
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

/// Arguments for `migrate`.
#[derive(clap::Args)]
pub struct MigrateArgs {}

/// `migrate`: run pending migrations.
pub async fn migrate(app: &App, _: MigrateArgs) -> Result<(), AppError> {
    crate::database::migrate(&app.pool).await?;
    tracing::info!("migrations up to date");
    Ok(())
}
