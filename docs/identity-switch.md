# The identity switch (migration step 5)

> Later: the `intf` session driver (`server::session_store`) was replaced by Laravel's own `database` driver and table; see docs/models-plan.md, "Sessions on Laravel's table". Mentions of `session_store` and `public_id` below describe v0.2.0.

Every signed-in page moves from the toolkit's router, session, CSRF, auth, Inertia and validation onto Laravel for Rust, and teams, two-factor and passkeys move onto `crates/identity`. Branch: `migrate/identity-switch` (from `migrate/laravel-rust`). It may be red in the middle; it merges back only when every gate below is green.

Rule for the whole migration: use Laravel for Rust where it can do the job; intf-native code where it can't; no new work in toolkit crates.

## Where things stand (start of the switch)

- `server::framework` builds the one Laravel `Application` (env from `config::laravel_env`, the DB connection from our options, the CLI, middleware removals). Its router serves `/up`, `/health/*`, `/install.sh` and the agent sockets natively (`server::edge`); every other request falls through to the toolkit `Routes` via `framework::forward`.
- Ready, not yet wired: `server::session_store::Sessions` (Laravel `SessionStore` over our `sessions` table, driver name `intf`), `server::sealer::AppSealer` (Laravel crypt, opens toolkit values), `server::passwords::check` (argon2 from the toolkit and Laravel bcrypt), `server::vite`, `identity::{teams, two_factor, passkeys, legacy}` (see each module's docs), `identity::legacy::{session_user, Keys::remember}`.
- Behaviour tests (the gate): `crates/server/tests/{sessions,teams,two_factor,passkeys,accounts,http,routes,...}.rs`, 431 tests total, all black-box HTTP through `TestApp`. They must pass unchanged, except where this document says a detail changes.

## Design

### Session, cookies, CSRF
- Laravel's web group middleware (EncryptCookies, StartSession, PreventRequestForgery) on every signed-in and guest page route.
- Session driver: `intf` (`session_store::Sessions`, registered with `registrar.sessions().extend("intf", ..)`); `SESSION_DRIVER=intf` through `laravel_env`.
- The `[session]` config section keeps loading the same keys (it's `session::Config` from the toolkit today; replace it with our own struct with the same keys and `deny_unknown_fields`) and maps onto Laravel's `SESSION_*` env: cookie name (`intf_session` in config/default.toml; tests use `session`), lifetime, SameSite, Secure (`server.secure_cookies`).
- CSRF: the Inertia client sends `X-XSRF-TOKEN` from the `XSRF-TOKEN` cookie; a missing or wrong token is 419, as today. The `XSRF-TOKEN` cookie name stays. Check how Laravel for Rust encodes it and that `TestApp` (which echoes the cookie into `x-xsrf-token`) still works.
- Keep the session's `public_id` (browser list id) across Laravel's id regeneration at sign-in (`session_store` gives a new row a new public id): carry it over.

### Auth
- Laravel's session guard over our `users` table: a `UserProvider` (find, find_for_login by email case-insensitive, update_password, update_remember_token) and `Authenticatable` for `users::User`.
- Sign-in checks the password with `server::passwords::check` (argon2 or bcrypt) and rehashes with `laravel::hash::make` when it says so; the 2FA password step uses the same check without signing in (`validate`).
- Remember me: Laravel's remember cookie. If its name isn't configurable (`remember_web`), the tests' cookie name changes from `remember` (a deliberate, documented test change).
- Sudo mode (password confirmation, 15 minutes, `/account/confirm-password`, intended URL from GET path or same-origin Referer, used once; JSON 423, pages 303): Laravel has none; build it in intf on the Laravel session.
- Email verification, password reset: keep intf's flows and tables (`email_verifications`, `password_resets`; one link a minute, reset expiry 60 min, hash-only tokens). Use Laravel's `Passwords`/`EmailVerification` only if they keep these tables and behaviour; otherwise port the toolkit logic into intf.
- Login throttle: keep `server::rate_limit` (`[rate_limits] login`, `ip+email`), per the tests.
- Social login (`socialite`): Laravel's `auth::social` if it covers GitHub/Google with the same callback URLs and PKCE/state; else port. Same user-matching rules (`users.rs` `find_or_create_social`).

### Carrying users across (one-time fallback)
- A middleware before auth: no Laravel session user, and an old toolkit session cookie present (name from `[session] cookie_name`): `legacy::Keys::decrypt::<String>(cookie_name, value, lifetime)` gives the session id; read its row; `legacy::session_user(data)` gives the user; log them in with Laravel (which regenerates), delete the old row. Else an old `remember` cookie: `legacy::Keys::remember(value, 400 days)`, compare the token with `users.remember_token` in constant time, log in with remember. Expire the old cookies either way.
- TOTP secrets: after the switch, `intf secrets:reencrypt` also re-seals `totp_secrets.secret_encrypted` (purpose `factor2/totp:{user_id}`); add it to `server::reencrypt`.

### Inertia
- `laravel::inertia` middleware in the web group, implemented by intf: `root_view` wraps `page.head()` + `server::vite` tags + `page.body()` in `embedded::ROOT_TEMPLATE`; `version()` is the `server::vite` manifest hash; `share()` gives what `server::shared` shares today; `error_page` renders `errors/show` (replaces `error_pages::ErrorPagesLayer`).
- Page names, prop names and shapes don't change (the Vue app and ts-rs types must not notice). `make types` must regenerate with no diff.

### Validation
- `laravel::validation` for request bodies (today `validate`'s `Valid<Json<T>>` in `requests/`). Error keys and messages stay the same (the Vue forms read `errors.<field>`). Inertia requests: redirect back with errors; JSON: 422 `{errors: {...}}`.

### Handlers
- All 20 modules in `handlers/` plus `users.rs`, `social.rs`, `access.rs`, `shared.rs`, `client_ip.rs`, `requests/` move to Laravel handler signatures. App state through `edge::Intf`; client IP through `ClientIp` (Axum impl exists). Route table must match `tests/fixtures/routes.txt` (method + path).
- Request defaults per group (record decisions here): web pages get Laravel's limits back (2 MB body, 30 s timeout) except the agent sockets, log streams and terminal socket; TrimStrings/ConvertEmptyStringsToNull only if no form relies on exact whitespace.
- Toolkit `Redirect::to_route("name")` becomes paths or `laravel::url::route(handler)`.

### Deleted at the end
`route` (router), `session`, `auth`, `csrf`, `securecookie`, `crypt`, `inertia`, `validate`, `socialite`, `teams`, `factor2`, `passkeys`, `framework::forward` and the fallback. `db`, `configured`, `throttle` only if nothing else needs them. Dev-dependencies on toolkit crates in `crates/identity` (compatibility tests) may stay.

## Foundation (phase A): what handlers stand on

Built on Laravel, wired in `framework::configure`, exercised only by `crates/server/tests/web_foundation.rs` on `/_t/*` test routes (`TestApp::with_web_routes`). No page route has moved yet.

- `web`: the `web` group (`XsrfHeader`, `legacy_sign_in::Capture`, `EncryptCookies`, `StartSession`, `legacy_sign_in::SignIn`, `PreventRequestForgery`, Inertia `pages::Pages`); `SessionSettings` (Laravel's `session` section from `[session]`); `WebSession` (Laravel's session as `identity::SessionData`, also an extractor); `wants_json`, `see_other`.
- `config::SessionConfig` replaces the toolkit's `session::Config`: same keys (`cookie_name`, `lifetime`, `same_site`, `secure` (ignored)), `deny_unknown_fields`, checked at load.
- `session_store::PUBLIC_ID` (`_public_id`): the row's public id, in the session.
- `guard`: `AuthUser` (`Authenticatable`, derefs to `users::User`), `Users` (`UserProvider`), `validate(email, password)`, `login(&auth, &user, remember)`, `attempt(&auth, email, password, remember)`.
- `sudo`: `RecentlyConfirmed` (extractor), `RequireConfirmedPassword` (middleware), `mark_confirmed`, `recently_confirmed`, `intended`, `CONFIRM_PATH`, `TIMEOUT`; session keys `_auth_password_confirmed_at`, `_auth_intended` (the toolkit's).
- `current_team`: `CurrentTeam { user, membership }` (extractor), `RequireCurrentTeam` (middleware), `MaybeTeam`.
- `pages`: `Pages` (`laravel::inertia::Middleware`), `error_pages` (installed with `with_errors`); `shared::props` (the shared props from a user and `SharedTeamOf`).
- `requests::teams::StoreTeam`: the worked validation example.
- `legacy_sign_in`: `Capture`, `SignIn`.

## Findings (phase A)

- **XSRF cookie encoding.** Laravel encrypts every cookie value (its encrypter; an HMAC of the cookie name inside) and percent-encodes the base64 result in `Set-Cookie` (`%2B`, `%2F`, `%3D`). `PreventRequestForgery` decrypts `X-XSRF-TOKEN` exactly as sent. Browsers (axios) decode the cookie before sending it; `TestApp` echoes the raw cookie, which gave 419. `web::XsrfHeader` percent-decodes the header first (base64 never contains `%`, so a decoded value passes unchanged). `TestApp` needs no change.
- **Session settings** go into Laravel's config in `with_config` (`web::SessionSettings::apply`), not through `laravel_env`: `SESSION_LIFETIME` is whole minutes and our lifetime is any duration. Driver `intf` (`Driver::Custom`), registered in `with_services` (`sessions().extend`), store built from the mounted app's pool. Cookie: `[session] cookie_name` (tests: `session`), `HttpOnly`, `SameSite` from config, `Secure` = `server.secure_cookies`, `Max-Age` = lifetime, `Path=/`. `XSRF-TOKEN`: same attributes, not `HttpOnly`.
- **Public id across sign-in.** Laravel destroys the old row and writes a new one at `regenerate`. `session_store` now puts the row's `public_id` into the payload it reads (`_public_id`), and a new row takes the payload's `_public_id` when there is one, so the browser list id survives sign-in. A brand-new session gets its id when first written; the handler sees it from the next request.
- **Remember cookie name: not configurable.** `remember_web` is a constant in `laravel-rust-http` (`auth/guard.rs`), value = encrypted JSON `{id, token, fingerprint}`, 400 days. The behaviour tests' `remember` cookie (`sessions.rs`) becomes `remember_web` when the sign-in handlers move.
- **Password checks.** Laravel's `Auth::attempt`/`validate`, `Auth::check_password` and the `current_password` rule check bcrypt only. Use `guard::validate`/`attempt` (argon2 or bcrypt, rehash) and `passwords::check` for current-password fields. bcrypt reads at most 72 bytes and `hash::make` refuses longer passwords (422), while `MAX_PASSWORD` is 128 and `min_password_length` may be up to 128: `guard::validate` keeps the argon2 hash of a password over 72 bytes; sign-up and password change need a decision (cap at 72 bytes, or keep argon2 for long passwords).
- **Fingerprints.** Laravel stores a keyed fingerprint of the password hash in the session and the remember cookie; a changed hash ends them. The argon2 → bcrypt rehash at a user's first password sign-in after the switch therefore signs out that user's other (carried-over) sessions once. The rehash happens before login, so the new session itself stays.
- **Guests.** `Authenticated<AuthUser>` answers a guest with 401 until a handler is marked `#[laravel::auth::page(login)]`; then pages redirect to it (the toolkit sent 303 to `/login`). Mark it when the login page moves.
- **Error pages.** Laravel's `error_page` renders the component with one prop, `error: {status, message}`; `errors/show` takes `{status, request, back, request_id, version, at}`. So `pages::error_pages` renders it from the error handler (`Errors::respond`) for 403/404/500 on Inertia routes that don't want JSON. It only sees errors (`laravel::abort!`, `Err`), not a handler's bare `StatusCode`: moved handlers return errors.
- **Shared props** are lazy props (computed once, when a page renders); the user is read before the handler. `palette` and `notifications` are `inertia::optional`: only on a partial reload that names them, as before. Laravel adds `sharedProps` (the shared keys) to the page object; the Vue client ignores it. Page objects are otherwise `{component, props, url, version}` with `props.errors`, and first visits embed `<script data-page="app" type="application/json">` + `<div id="app">`, as the toolkit did.
- **Validation.** `laravel::validation::Validate` derive with `.message("…")` per rule keeps the toolkit's messages; `required` treats blank text as missing; `max_length` counts characters. JSON: `422 {"message", "errors": {field: [messages]}}`. Inertia: redirect back (`302` after a `POST`; Inertia makes it `303` after `PUT`/`PATCH`/`DELETE`; the toolkit sent `303`) with `props.errors.<field>` = the first message on the next page, once.
- **Legacy sign-in.** The toolkit session cookie has the same name as Laravel's, and `EncryptCookies` drops values that don't decrypt, so `legacy_sign_in::Capture` reads the toolkit's cookies before it. A browser's first non-GET request after the switch still carries the toolkit's `XSRF-TOKEN`: 419 until a page load gives it Laravel's.
- **Tests** hash with bcrypt cost 4 (`TestApp::with_web_routes` sets `hashing.rounds`).

## Gates
- `cargo test --workspace` green on SQLite and on Postgres (`TEST_DATABASE_URL=postgres://intf@127.0.0.1:5432/intf_test`; two agents.rs tests are flaky on Postgres on master too).
- Test count ≥ 431; no `#[ignore]`; behaviour tests changed only as this document allows.
- Route snapshot unchanged; `make types` no diff; `deno task check` and `deno task build` pass.
- Release binary serves the UI with no `resources/` on disk.
- Upgrade test: master binary on a DB copy, sign in (password, remember, 2FA trusted browser, passkey), stop; branch binary on the same DB: still signed in, trusted browser still trusted, passkey and TOTP still work, `secrets:reencrypt` re-seals.

## Stored formats the toolkit wrote (read them byte for byte)

### crypt (Encrypter) — TOTP secrets, alert channel settings
- Layout: `0x01` ‖ key id (4 bytes = first 4 of HMAC-SHA256(key, "crypt/id")) ‖ 24-byte nonce ‖ ciphertext+tag
- Cipher: XChaCha20-Poly1305, key = HMAC-SHA256(key, "crypt/encrypt"), AAD = purpose string
- Purposes: TOTP `factor2/totp:{user_id}`; alert channels `intf.alert_channel.v1`

### totp_secrets
- user_id PK, secret_encrypted, confirmed_at, last_used_step, created_at (unix secs)
- secret = 20 random bytes, shown base32; SHA1, 6 digits, 30 s, skew ±1, whitespace stripped
- accept only if step > last_used_step (atomic update); confirm sets last_used_step

### backup_codes
- id, user_id, code_hash (SHA-256 raw 32 bytes of code lowercased, whitespace and `-` removed), used_at
- code: 20 random bytes → ALPHABET[b & 31], ALPHABET = "abcdefghijkmnpqrstuvwxyz23456789", `-` at index 10; 10 per set; regenerate deletes all rows

### trusted_devices + cookie `two_factor_trusted`
- uuid (v7), user_id, token_hash UNIQUE (SHA-256 of token string), user_agent (≤512), ip, expires_at (+30 d), last_used_at, created_at
- token: 32 random bytes base64url-nopad
- cookie value = securecookie sign("two_factor_trusted", (user_id, token)): payload = 8-byte BE unix ts ‖ JSON `[user_id,"token"]`; tag = HMAC-SHA256(key=HMAC-SHA256(k,"securecookie/sign"), u32BE(len name) ‖ name ‖ payload); value = base64url-nopad(payload ‖ tag); max age 30 d
- Set-Cookie: `Path=/; Max-Age=2592000; HttpOnly; SameSite=Lax[; Secure]`

### passkeys
- id, public_id (uuid v7), user_id, name (trimmed), credential_id BLOB UNIQUE, user_handle (uuid v4, one per user, reused), credential (webauthn-rs 0.6.2 `Passkey` serde JSON; TEXT sqlite / jsonb pg), last_used_at, created_at
- RP id = host of app.url, origin = app.url, rp_name = app.name; residentKey Preferred; excludeCredentials = user's keys
- webauthn-rs 0.6.2 features `danger-allow-state-serialisation`, `conditional-ui`; ceremonies in session (5 min, single read): `_passkeys_register`, `_passkeys_second_factor`, `_passkeys_login`; pending 2FA login `_factor2_pending` {user_id, remember, expires_at}

### Throttle keys
- `two-factor:{user}|{ip}`, `passkeys:login|{ip}`, `passkeys:second-factor:{user}|{ip}`

### Teams
- teams(id, uuid v7 BLOB/uuid, organization_id NULL, name, mesh_range[intf]); team_members(team_id, user_id, role owner|admin|member) PK(team,user); users.current_team_id
- session keys: `current_team`, `_teams_intended`


## Decisions (after phase A)
- **Password length (decided 2026-12-02): cap new passwords at 72 bytes**, bcrypt's limit. Sign-up, password change and reset reject longer ones with a clear message on the `password` field ("Must be at most 72 bytes." or similar; count UTF-8 bytes, not characters). `accounts.min_password_length` stays as is. Existing users with longer passwords keep their argon2 hash: `passwords::check` verifies it, and it isn't rehashed (bcrypt can't hold it) until they change the password.
- Accepted one-time effects: a user's first password sign-in after the switch rehashes to bcrypt and signs out their other carried-over sessions once; a browser's first form post after the deploy may get a 419 until it loads a page.
- Accepted test changes: the remember cookie is `remember_web` (Laravel constant); validation redirects after POST are 302 where the toolkit sent 303. Any other behaviour test change needs a reason written here.
- The session switches for all pages at once: a page on Laravel can't see a toolkit sign-in and the old-cookie fallback consumes the toolkit row, so pages can't be moved group by group with the suite green in between.

## The switch (phase B): what landed and how it differs

Every route is on Laravel's router (`server::routes`, in the `web` group; health checks, the installer and the agent sockets without a group in `server::framework`). The toolkit router, `framework::forward` and its fallback are gone. `server` no longer depends on `route`, `session`, `auth`, `csrf`, `securecookie`, `crypt`, `inertia`, `validate`, `socialite`, `teams`, `factor2` or `passkeys`; `crypt` and `securecookie` stay as dev-dependencies, to write values the way the toolkit did in compatibility tests. `db` (`Uuid<T>`, `PoolConfig`), `configured` (config loading) and `throttle` (`rate_limit`'s sliding windows) stay. (`throttle` since replaced by Laravel's limiter: see "Rate limits on Laravel" in `models-plan.md`.)

- **Handlers** take Laravel extractors: `edge::Intf` (state, derefs to `App`), `Authenticated<AuthUser>`/`Auth<AuthUser>`, `sudo::RecentlyConfirmed`, `current_team::{CurrentTeam, MaybeTeam}`, `access::{PoolAccess, ManagePool, MachineAccess}` (Laravel extractors now; `{pool}`/`{machine}` from `CurrentRoute`), `client_ip::{ClientIp, Visitor}`, `Params<T>`, `Valid<T>` last. Errors are `laravel::Error` (`handlers::{invalid, not_found, forbidden, server_error, limited}`), so 403/404/500 render `errors/show`.
- **Redirects** stay `303` (`handlers::to`), as the toolkit's were. Validation failures from `Valid<T>` and `invalid(..)` are Laravel's (`302` back after a `POST` for Inertia, `422 {message, errors}` for JSON).
- **Guests**: a `401` from the guard becomes `303 /login` for anything that isn't a JSON client (`pages::error_pages`), not through `#[laravel::auth::page(login)]`, whose redirect is an absolute URL (the tests read `/login`). Guest-only pages use `web::RedirectIfSignedIn` (`303 /`; Laravel's `RedirectIfAuthenticated` also redirects absolutely).
- **Password fingerprint: off** (deviation). `AuthUser::auth_password` is `None`, so Laravel's session/remember fingerprint is constant. Sessions end explicitly, as the toolkit ended them: a password change deletes the user's other session rows and clears the remember token (`server::sessions`), a reset clears the remember token and ends other sessions when asked (`sign_out_others`), "sign out other browsers" / "sign out this browser" delete rows. Reason: with the fingerprint, an out-of-band hash change (the behaviour test `an_account_without_a_password_cant_use_one` sets it to `NULL`) signs the user out, which the toolkit never did; and the argon2 → bcrypt rehash at a carried-over user's first sign-in no longer signs out their other sessions (the "accepted one-time effect" above doesn't happen).
- **Passwords**: Laravel checks none; `guard::validate` (argon2 or bcrypt, rehash) and `passwords::check` for current-password fields. New passwords are capped at 72 bytes in `AccountsConfig::check_password` ("Must be at most 72 bytes.", on `password`), for sign-up, change and reset.
- **Login throttle** (`[rate_limits] login`, key `login:{email}|{ip}`), two-factor (`two-factor:{user}|{ip}`) and passkeys (`passkeys:login|{ip}`, `passkeys:second-factor:{user}|{ip}`, also for sudo confirmation) are counted in the handlers with the same rules as the toolkit (check, hit on failure, clear on success), on limiters built once in `App` (`login_limiter`, `two_factor_limiter`).
- **Email verification and password reset** are ported into `users.rs` (same tables, one link a minute, 60-minute expiry, hash-only tokens). Laravel's `Passwords`/`EmailVerification` keep their own tables and link shapes, so they aren't used.
- **Social sign-in** is ported into `server::social` (GitHub, Google: same endpoints, scopes, `state` and PKCE in the session, `_oauth_*:{provider}` keys). `[socialite.*]` loads into `social::ProviderConfig` (same keys). Callback errors are flashed with `Redirect::with_errors` (`errors.email` on the login page, `errors.provider` on the account page).
- **Trusted browsers**: the cookie is now Laravel-encrypted (`{user_id}:{token}`); a toolkit-signed value, which `EncryptCookies` drops, is kept aside by `legacy_sign_in::Capture` (`LegacyTrust`) and still passes (`TwoFactor::check`).
- **`secrets:reencrypt`** also re-seals `totp_secrets.secret_encrypted` (purpose `factor2/totp:{user_id}`).
- **Inertia**: page names and props unchanged. Laravel writes `/` as `\/` in the embedded page JSON; `pages::Pages::root_view` writes it plain again (`<` stays `<`). Laravel adds a `head` prop and `sharedProps` to the page object; the Vue app ignores them. `pools/activity`'s `events` is `inertia::merge(..)` (the toolkit's `Merge`).
- **Request bodies that don't parse** as a domain enum or a WebAuthn credential (`protocol`, `mode`, `scopes`, `kind`, `credential`) are a `400`, as before: `laravel::validation::Validate` can't hold those types, so the forms take text/JSON and the handlers parse them.
- **Session keys without dots** (Laravel reads a dot as a path): flashed `two_factor_backup_codes`, `api_token_created`, `join_token_created`, `alert_channel_created` (were dotted; flashes only live one request), the add-machine draft `add_machine:{pool}` (an in-progress draft from before the deploy is dropped once).
- **Request defaults**: pages keep Laravel's limits (2 MB body, 30 s); the agent sockets and the terminal socket opt out. `TrimStrings`/`ConvertEmptyStringsToNull`/`SpoofMethods` stay off (forms keep exact whitespace).
- **Files and 404**: the router's fallback (in the `web` group) serves embedded files, then `public/` (tower-http `ServeDir`), else a 404 rendered as `errors/show`. Unmatched paths therefore start a session like any page.
- **Commands**: `route:list` is Laravel's; `session:prune` deletes expired rows itself. Request ids and request logging are Laravel's (`middleware::TraceLayer` and its unit test are gone).

### Behaviour-test changes
- `remember` → `remember_web` (`sessions.rs`, `passkeys.rs`): allowed above.
- Imports only, no assertion changed: `route::http::*` → `laravel::axum::http::*` (all tests), `route::ClientAddr` → `ConnectInfo<SocketAddr>` (`accounts.rs`, the harness), `route::IntoResponse` → `laravel::http::IntoResponse` (`http.rs`), `socialite::{ProviderConfig, SocialUser}` → `server::social::*` (`social.rs`, `routes.rs`), `auth::hash_token` → `server::users::hash_token` (`api_tokens.rs`). Reason: those toolkit crates are no longer dependencies; the types and values are the same.
- `routes.rs` reads Laravel's table only (the snapshot file is unchanged).
- `web_foundation.rs` writes the toolkit's values itself (an argon2 hash, a toolkit session row and cookie, a signed remember cookie), since sign-up no longer goes through the toolkit.
- `reencrypt.rs`: a new test for TOTP secrets.

## Security fixes from the review (before merging the switch)
An independent review of the switch found no new hole; it found four old ones, fixed here (each with a test):
1. **Linking a new GitHub/Google account no longer grants sudo mode, and needs it.** Before, a stolen session could link the attacker's own provider account and get sudo (email change, 2FA off, terminal). Now only a sign-in with a provider account *already* linked to the signed-in user counts as confirmation; linking a new one while signed in requires a recent password or passkey confirmation (`SocialError::NeedsConfirmation`). Test: `social.rs::linking_a_new_provider_while_signed_in_needs_sudo`.
2. **Password confirmation and password change are rate limited** like sign-in (`[rate_limits] login`), on one key `confirm:{user}|{ip}` for both. Test: `sessions.rs::password_confirmation_is_limited_like_sign_in`.
3. **A password reset always ends every other session** (it's how people recover an account). The `sign_out_others` field is accepted and ignored; the reset page's checkbox became a note. Test: `sessions.rs::a_password_reset_signs_out_every_other_browser`.
4. **A provider sign-in links by email only to a verified account** (`SocialError::UnverifiedAccount`): someone could otherwise sign up with your address first. Behaviour-test change: `social.rs::who_a_provider_user_becomes` now verifies Sam before linking by email, and asserts the unverified case is refused.

Left as follow-ups (low, old): limiter check-then-hit isn't atomic under parallel requests; reset/verification tokens appear in request-path logs; forgot-password and argon2-vs-bcrypt timing reveal which emails have accounts; `GET …/terminal` changes state on a GET (still behind sudo).
