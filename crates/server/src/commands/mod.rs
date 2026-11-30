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
}
