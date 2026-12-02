//! Team forms.
//!
//! [`NewTeam`] is the toolkit `validate` form the current handler takes; [`StoreTeam`] is the
//! same form on `laravel::validation`, the worked example for moving the rest:
//!
//! - Derive `laravel::validation::Validate` and say who may submit it (`#[validate(authenticated)]`
//!   for signed-in forms, `anyone` for the sign-in pages): `ValidatesRequest` needs it.
//! - Keep the toolkit's messages, word for word, with `.message("...")` on each rule: the Vue
//!   forms show them, and the tests read them. Laravel's `required` treats blank text as missing,
//!   as the toolkit did; `max_length` counts characters, as the toolkit's `max` did for text.
//! - Field names (and so the error keys) are the struct's, as before.
//! - Handlers take `laravel::validation::Valid<StoreTeam>` as their last argument. A JSON client
//!   gets `422 {"message", "errors": {"name": ["This field is required."]}}`; an Inertia form a
//!   redirect back, the page's `errors.name` holding the first message.

use serde::Deserialize;
use validate::Validate;

/// `POST /teams`.
#[derive(Deserialize, Validate)]
pub struct NewTeam {
    /// e.g. "Sam's lab".
    #[validate(required, max = 80)]
    pub name: String,
}

/// `POST /teams`, on `laravel::validation`.
#[derive(Debug, Deserialize, laravel::validation::Validate)]
#[validate(authenticated)]
pub struct StoreTeam {
    /// e.g. "Sam's lab".
    #[validate(
        required.message("This field is required."),
        max_length(80).message("Must be at most 80 characters.")
    )]
    pub name: String,
}
