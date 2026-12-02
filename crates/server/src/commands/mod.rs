//! Commands the binary runs (`intf <command>`), as Laravel for Rust console commands.
//! `serve` runs when none is given. Each one builds the app's state itself; registered by
//! the application, they replace Laravel's commands of the same name (`serve`, `route:list`,
//! `migrate`).

use laravel::console::Commands;

use crate::{error::AppError, state::App};

/// Every command the binary runs.
pub fn register(commands: &mut Commands) {
    commands
        .add::<Serve>()
        .add::<RouteList>()
        .add::<ConfigShow>()
        .add::<Migrate>()
        .add::<Backup>()
        .add::<Restore>()
        .add::<SessionPrune>()
        .add::<SecretsReencrypt>()
        .add::<MigrateFresh>()
        .add::<KeyGenerate>()
        .add::<DbSeed>()
        .add::<SchemaDump>()
        .add::<MakeMigration>();
}

/// Rewrite secrets still in the toolkit's encryption format in Laravel's, after a backup.
#[derive(clap::Parser)]
#[command(name = "secrets:reencrypt")]
struct SecretsReencrypt {
    /// Postgres: you took a backup (pg_dump or your provider's). SQLite backs up by itself.
    #[arg(long)]
    backed_up: bool,
}

#[laravel::console::command]
impl SecretsReencrypt {
    async fn handle(self) -> laravel::Result<u8> {
        exit(
            async {
                let app = state().await?;
                let backup = if self.backed_up {
                    crate::reencrypt::Backup::AlreadyTaken
                } else {
                    crate::reencrypt::Backup::Take
                };
                let n = crate::reencrypt::run(&app, backup).await?;
                println!("re-encrypted {n} secret(s)");
                Ok::<_, AppError>(())
            }
            .await,
        )
    }
}

/// Laravel's own commands that would act on intf's data its way: `migrate:fresh` drops every
/// table, `key:generate` replaces APP_KEY (everyone signed out, stored secrets unreadable), and
/// the rest write Laravel-shaped files intf doesn't read. Hidden, and they refuse.
macro_rules! refuse {
    ($($ty:ident = $name:literal, $instead:literal;)*) => {$(
        #[derive(clap::Parser)]
        #[command(name = $name, hide = true, disable_help_flag = true)]
        struct $ty {
            #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
            _rest: Vec<String>,
        }

        #[laravel::console::command]
        impl $ty {
            async fn handle(self) -> laravel::Result<u8> {
                eprintln!(concat!("error: intf doesn't support `", $name, "`. ", $instead));
                Ok(1)
            }
        }
    )*};
}

refuse! {
    MigrateFresh = "migrate:fresh", "Use `intf restore` to go back to a backup.";
    KeyGenerate = "key:generate", "Use `make key`; a new key signs everyone out and loses encrypted data.";
    DbSeed = "db:seed", "intf has no seeders.";
    SchemaDump = "schema:dump", "Migrations live in migrations/ and migrations-pg/.";
    MakeMigration = "make:migration", "Add a pair to migrations/ and migrations-pg/ by hand.";
}

/// Build what every command but `config:show` needs, on the application's database pool.
async fn state() -> Result<App, AppError> {
    // ponytail: main loaded the config too (for logging and the application); loading is cheap.
    let cfg = crate::config::Config::load(crate::config::DIR)?.value;
    let db = crate::database::pool(&cfg.database).await?;
    App::new(cfg, db)
}

/// Run one of the toolkit's command functions, whose futures aren't `Send` (Laravel's
/// commands must be), on a blocking thread.
// ponytail: goes away with the `route` and `session` swaps.
async fn toolkit<F, Fut, T>(f: F) -> T
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = T>,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(move || tokio::runtime::Handle::current().block_on(f()))
        .await
        .expect("command thread panicked")
}

/// The exit code for a command's result; errors print the way they always have.
fn exit<E: std::fmt::Display>(result: Result<(), E>) -> laravel::Result<u8> {
    Ok(result.map_or_else(
        |e| {
            eprintln!("error: {e}");
            1
        },
        |()| 0,
    ))
}

/// Serve the panel on `server.addr` until the process stops.
#[derive(clap::Parser)]
#[command(name = "serve")]
struct Serve {
    #[command(flatten)]
    args: ServeArgs,
}

#[laravel::console::command(long_running)]
impl Serve {
    async fn handle(self, laravel: &laravel::Application) -> laravel::Result<u8> {
        exit(
            async {
                let app = state().await?;
                crate::framework::mount(laravel, crate::routes::build(app.clone())?, app.clone()).await;
                laravel.boot().await.map_err(|e| AppError::Config(format!("boot: {e}")))?;
                serve(&app, laravel.clone().into_router(), self.args).await
            }
            .await,
        )
    }
}

/// List the panel's routes.
#[derive(clap::Parser)]
#[command(name = "route:list")]
struct RouteList {
    #[command(flatten)]
    args: route::command::ListArgs,
}

#[laravel::console::command]
impl RouteList {
    async fn handle(self) -> laravel::Result<u8> {
        exit(
            async {
                let app = state().await?;
                let routes = crate::routes::build(app.clone())?;
                let Ok(()) = toolkit(move || async move { route::command::list(&routes)(&app, self.args).await }).await;
                Ok::<_, AppError>(())
            }
            .await,
        )
    }
}

/// Show every config key set in files or env vars; secrets print as `<redacted>`.
#[derive(clap::Parser)]
#[command(name = "config:show")]
struct ConfigShow;

#[laravel::console::command]
impl ConfigShow {
    async fn handle(self) -> laravel::Result<u8> {
        exit(crate::config::show())
    }
}

/// Run pending migrations.
#[derive(clap::Parser)]
#[command(name = "migrate")]
struct Migrate {
    #[command(flatten)]
    args: MigrateArgs,
}

#[laravel::console::command]
impl Migrate {
    async fn handle(self) -> laravel::Result<u8> {
        exit(async { migrate(&state().await?, self.args).await }.await)
    }
}

/// Copy the SQLite database now, to `backup.dir` and the bucket if set.
#[derive(clap::Parser)]
#[command(name = "backup")]
struct Backup {
    #[command(flatten)]
    args: BackupArgs,
}

#[laravel::console::command]
impl Backup {
    async fn handle(self) -> laravel::Result<u8> {
        exit(async { backup(&state().await?, self.args).await }.await)
    }
}

/// Put a backup back as the database. Stop `intf serve` first.
#[derive(clap::Parser)]
#[command(name = "restore")]
struct Restore {
    #[command(flatten)]
    args: RestoreArgs,
}

#[laravel::console::command]
impl Restore {
    async fn handle(self) -> laravel::Result<u8> {
        exit(async { restore(&state().await?, self.args).await }.await)
    }
}

/// Delete expired sessions.
#[derive(clap::Parser)]
#[command(name = "session:prune")]
struct SessionPrune {
    #[command(flatten)]
    args: session::command::PruneArgs,
}

#[laravel::console::command]
impl SessionPrune {
    async fn handle(self) -> laravel::Result<u8> {
        exit(
            async {
                let app = state().await?;
                toolkit(move || async move {
                    session::command::prune(crate::backend::Sessions::new(&app.pool))(&app, self.args).await
                })
                .await
                .map_err(|e| AppError::Config(e.to_string()))
            }
            .await,
        )
    }
}

/// Arguments for `serve`. The address comes from `server.addr`.
#[derive(clap::Args)]
pub struct ServeArgs {}

/// `serve`: listen on `server.addr` and serve the routes until the process stops.
async fn serve(app: &App, router: laravel::axum::Router, _: ServeArgs) -> Result<(), AppError> {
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
    let listener =
        tokio::net::TcpListener::bind(addr).await.map_err(|e| AppError::Config(format!("server.addr {addr}: {e}")))?;
    tracing::info!(%addr, "listening");
    laravel::task::spawn(crate::agents::watch::run(app.clone()));
    laravel::task::spawn(crate::backup::daily(app.clone()));
    laravel::task::spawn(crate::alerts::evaluate::run(app.clone()));
    laravel::task::spawn(crate::alerts::deliver::run(app.clone()));
    laravel::task::spawn(crate::releases::run(app.clone()));
    let stop = {
        let app = app.clone();
        async move {
            stop_signal().await;
            tracing::info!("stop signal: draining");
            app.drain();
        }
    };
    crate::serve::serve(listener, router, stop, app.cfg.server.drain_grace)
        .await
        .map_err(|e| AppError::Config(format!("serve: {e}")))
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

/// Arguments for `backup`.
#[derive(clap::Args)]
pub struct BackupArgs {}

/// `backup`: copy the SQLite database now, to `backup.dir` and the bucket if set.
pub async fn backup(app: &App, _: BackupArgs) -> Result<(), AppError> {
    let file = crate::backup::run(&app.pool, &app.cfg.backup).await?;
    println!("{}", file.display());
    Ok(())
}

/// Arguments for `restore`.
#[derive(clap::Args)]
pub struct RestoreArgs {
    /// The backup file to put back, e.g. storage/backups/intf-20261201T030000Z.db.
    file: std::path::PathBuf,
}

/// `restore`: put a backup back as the database. Stop `intf serve` first; it refuses
/// while the panel holds the database.
pub async fn restore(app: &App, args: RestoreArgs) -> Result<(), AppError> {
    app.pool.close().await;
    let target = crate::backup::restore(&app.cfg.database, &args.file).await?;
    println!("restored {} to {}", args.file.display(), target.display());
    Ok(())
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
