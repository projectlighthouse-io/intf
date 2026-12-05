//! `sessions`: Laravel's `database` session driver's table. The driver reads and writes it;
//! this model is for the browser list, ending sessions, pruning and the legacy sign-in.

use laravel::{model::model, time::Timestamp};

/// A stored session, in the columns Laravel's driver writes on every save.
#[model(table = "sessions")]
pub(crate) struct SessionRow {
    /// The session id: the cookie's secret. Never shown.
    #[key]
    pub id: String,
    /// Who is signed in, `None` for a guest.
    pub user_id: Option<i64>,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    /// Laravel's session attributes as JSON (sessions aren't encrypted).
    pub payload: String,
    /// The last request's time; the session expires a lifetime after it.
    pub last_activity: Timestamp,
}
