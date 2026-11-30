//! Commands the binary runs (`intf <command>`).

use command::Commands;
use route::Routes;

use crate::state::App;

/// Every command the binary runs. `serve` runs when none is given.
pub fn register(routes: &Routes) -> Commands<App> {
    Commands::new()
        .default("serve", route::command::serve(routes))
        .add("route:list", route::command::list(routes))
        .add("config:show", crate::config::show)
        .add("migrate", migrate)
}

/// Arguments for `migrate`.
#[derive(clap::Args)]
pub struct MigrateArgs {}

/// `migrate`: run pending migrations.
pub async fn migrate(app: &App, _: MigrateArgs) -> Result<(), crate::error::AppError> {
    crate::database::migrate(&app.db).await?;
    tracing::info!("migrations up to date");
    Ok(())
}
