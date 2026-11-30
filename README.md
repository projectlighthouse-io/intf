# intf

A self-hosted control plane that joins your machines (a cloud droplet, a Raspberry Pi, a Mac
mini) into one private WireGuard mesh. You see which machines are online, ping between them, and
open a web terminal on any of them, with every action written to an activity log.

Phase 1 covers connectivity only. Apps, alerts, access rules, relays and production deploy
tooling come later.

## How it fits together

```
 browser ──HTTPS──▶  intf (panel + API, SQLite)  ◀──WebSocket── intf-agent (each machine)
                                                                   │
                         hub ◀──────── WireGuard ────────────────▶ spokes
```

- **`intf`** is the panel. It is a single binary that serves the Vue UI and the agent endpoints, and it
  keeps everything in one SQLite file.
- **`intf-agent`** runs as root on each machine. It joins with a one-time token, then holds a
  WebSocket to the panel. The panel pushes the WireGuard config over it; the agent sends back
  heartbeats, metrics and ping results, and carries terminal sessions.
- **The mesh is hub and spoke.** The first machine with a public IP becomes the hub. The other
  machines reach each other through it.
- **The mesh does not depend on the panel.** If the panel goes down, machines keep talking.

## Run it locally

You need:

- Rust. The version is pinned in `rust-toolchain.toml`, and rustup installs it on first use.
- [Deno](https://deno.com) 2.9.8 (`.dvmrc`) for the UI.

```sh
make key                                            # .env with a fresh APP_KEY; keep it secret
make migrate                                        # creates storage/intf.db
make fe-dev                                         # Vite, in one terminal
make dev                                            # the panel on http://localhost:3000, in another
```

1. Open the panel. The first account you register becomes the owner. Sign-up closes after that
   unless `accounts.registration_open` is on.
2. Create a team, then create a pool.
3. Use **Add machine** to get an install command.

In development, mail goes to the log (`MAIL_URL=log`). That includes reset links and
verification links.

You can try the agent without WireGuard: `INTF_DRIVER=fake intf-agent …` changes nothing on the
machine. Never use `fake` in production.

## Adding machines

**Add machine** shows a command like this one, with a single-use token that lasts 15 minutes:

```sh
curl -fsSL https://panel.example/install.sh | sudo sh -s -- --join join_… --name pi-4
```

`/install.sh` runs these steps:

1. Works out the OS and CPU.
2. Downloads `intf-agent` from the panel's `public/agent/intf-agent-<os>-<arch>`.
3. Joins the pool.
4. Installs a service: systemd on Linux, a launch daemon on macOS.

Build the agent for each target you use and put the binaries in `public/agent/`:

| Machine              | File                         | Needs                                         |
| -------------------- | ---------------------------- | --------------------------------------------- |
| Linux x86_64         | `intf-agent-linux-x86_64`    | `wireguard-tools` (`apt install wireguard-tools`) |
| Raspberry Pi (64-bit)| `intf-agent-linux-aarch64`   | `wireguard-tools`                             |
| Raspberry Pi (32-bit)| `intf-agent-linux-armv7`     | `wireguard-tools`                             |
| Mac (Apple silicon)  | `intf-agent-macos-aarch64`   | `brew install wireguard-go wireguard-tools`   |

To allow web terminals, name the Unix users they may run as before you install, for example
`INTF_TERMINAL_USERS=sam`. If you leave it empty, terminals are off on that machine.

The hub needs a public IP and its WireGuard UDP port (51820 by default) open in its firewall.

## Configuration

Settings live in `config/default.toml`, and `config/<APP_ENV>.toml` overrides them. Each setting
is documented in place. `intf config:show` prints the merged result with secrets hidden. The
values you are most likely to change:

| Setting                    | Env           | Why                                                        |
| -------------------------- | ------------- | ---------------------------------------------------------- |
| `app.url`                  | `APP_URL`     | Where people reach the panel. Passkeys are bound to its host. |
| `server.addr`              | `INTF_ADDR`   | The address the panel listens on.                         |
| `crypt.app_key`            | `APP_KEY`     | Required. Comma-separate keys, newest first, to rotate.   |
| `mail.url`                 | `MAIL_URL`    | SMTP URL. `log` writes mail to the log instead.           |
| `server.trusted_proxies`   |               | Set this when a reverse proxy sits in front, so client IPs are right. |
| `server.hsts`              |               | Turn on once the panel is served over HTTPS.              |
| `rate_limits.*`            |               | One limit per feature: login, join, ping, terminal and others. |

## Commands

| Command               | Does                                                      |
| --------------------- | --------------------------------------------------------- |
| `intf` / `intf serve` | Serves the panel and runs the background checks.          |
| `intf migrate`        | Applies database migrations.                              |
| `intf route:list`     | Lists the HTTP routes.                                    |
| `intf config:show`    | Prints the merged config.                                 |
| `intf session:prune`  | Deletes expired sessions.                                 |
| `intf-agent join`     | Joins a pool with a token, then keeps running (`--exit` stops after joining). |
| `intf-agent run`      | Connects with the saved credential.                       |

## Security notes

- **Join tokens.** A token is single-use and short-lived, and only its hash is stored.
- **Agent credentials.** Each agent gets a credential when it joins, and only its hash is stored.
  The agent keeps its credential in `/var/lib/intf/state.json`, mode 0600.
- **WireGuard keys.** Private keys are made on each machine and never leave it. They reach `wg`
  on stdin, never on a command line.
- **Logs.** Tokens, credentials and terminal keystrokes print as `[redacted]`.
- **Terminals.** A terminal runs only as a Unix user the machine itself allows
  (`INTF_TERMINAL_USERS`), and only for team owners and admins who have confirmed their password
  recently. The activity log records who opened it, but not what was typed.
- **Web protections.** Every form has CSRF protection. Cookies are `HttpOnly` and `SameSite=Lax`,
  and `Secure` unless `server.secure_cookies` is off. The panel sends a strict CSP and security
  headers on every response.

## Development

| Target                   | Runs                                                              |
| ------------------------ | ----------------------------------------------------------------- |
| `make key`               | puts an `APP_KEY` in `.env`, keeping any existing one (`FORCE=1` replaces it) |
| `make fmt` / `fmt-check` | rustfmt                                                           |
| `make lint`              | clippy, with warnings treated as errors                           |
| `make test`              | every Rust test                                                   |
| `make types`             | regenerates `resources/js/types/` from the Rust view structs (ts-rs) |
| `make fe-check`          | vue-tsc                                                           |
| `make fe-test`           | vitest                                                            |
| `make fe-preview`        | every page with sample data, no backend                           |
| `make fe-build`          | `public/build`, which the panel serves                            |

The workspace has these crates:

- `domain`: types and store traits.
- `store`: SQLite.
- `server`: the panel.
- `agent`.
- `wg`: the WireGuard drivers: `linux`, `macos` and `fake`.
- `proto`: agent messages.

## License

AGPL-3.0-only. See `LICENSE`.
