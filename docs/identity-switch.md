# The identity switch (migration step 5)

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

