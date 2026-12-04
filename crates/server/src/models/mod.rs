//! Laravel models over the sign-in tables, private to `server`: `users`, `api_tokens`,
//! `password_resets`, `email_verifications`, `social_accounts` and Laravel's `sessions`.
//!
//! These tables have no `domain::store` trait: their code has always been `server`'s
//! ([`crate::users::UserStore`], the guard behind Laravel's auth, the account pages), so their
//! models live here rather than in `store` (docs/models-plan.md, Findings). They follow
//! `store`'s conventions (`crates/store/src/models/mod.rs`): a model is a row, named after a
//! row of its table; the app type ([`crate::users::User`], [`crate::api_tokens::ApiToken`])
//! comes from it with `From` in the same file; `created_at` is Laravel's
//! (`laravel::time::Timestamp`), every other time column unix seconds; read-then-write work
//! runs in `laravel::db::transaction`, and never mixes in raw sqlx queries.
//!
//! Model queries need an application context: every request, command and task has one.

mod api_tokens;
mod sessions;
mod users;

pub(crate) use api_tokens::ApiTokenRow;
pub(crate) use sessions::SessionRow;
pub(crate) use users::{EmailVerificationRow, PasswordResetRow, SocialAccountRow, UserRow};
