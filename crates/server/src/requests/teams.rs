//! Team forms.

use serde::Deserialize;
use validate::Validate;

/// `POST /teams`.
#[derive(Deserialize, Validate)]
pub struct NewTeam {
    /// e.g. "Sam's lab".
    #[validate(required, max = 80)]
    pub name: String,
}
