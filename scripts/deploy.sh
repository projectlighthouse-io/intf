#!/bin/sh
# Install or update intf on a Linux server you can ssh into as root: the binary, a systemd
# service, Caddy for HTTPS, and nightly backups (inside intf). A convenience, not part of
# the product: docs/deploy.md says what it does, so you can do it by hand instead.
#   scripts/deploy.sh <host> <domain> [binary]
# Re-running it updates the binary, keeps /etc/intf/env and the data, and restarts.
set -eu

HOST="${1:?usage: scripts/deploy.sh <host> <domain> [binary]}"
DOMAIN="${2:?usage: scripts/deploy.sh <host> <domain> [binary]}"
BIN="${3:-target/x86_64-unknown-linux-musl/release/intf}"
[ -f "$BIN" ] || { echo "no $BIN: run make release first" >&2; exit 1; }

echo "Copying the binary to $HOST..."
scp -q "$BIN" "root@$HOST:/usr/local/bin/intf.new"

ssh "root@$HOST" DOMAIN="$DOMAIN" sh -s <<'REMOTE'
set -eu
id intf >/dev/null 2>&1 || useradd --system --home /var/lib/intf --shell /usr/sbin/nologin intf
install -d -o intf -g intf -m 0700 /var/lib/intf /var/lib/intf/backups
install -d -m 0755 /etc/intf

# Settings that differ per install. Made once; edit it and restart to change them.
if [ ! -f /etc/intf/env ]; then
  umask 077
  cat > /etc/intf/env <<ENV
APP_ENV=production
APP_URL=https://$DOMAIN
APP_KEY=$(head -c 32 /dev/urandom | base64)
DATABASE_URL=sqlite:///var/lib/intf/intf.db
SERVER_HOST=127.0.0.1
SERVER_PORT=3000
INTF_BACKUP_DIR=/var/lib/intf/backups
ENV
  echo "Wrote /etc/intf/env (keep a copy of APP_KEY: backups are useless without it)."
fi

mv /usr/local/bin/intf.new /usr/local/bin/intf
chmod 0755 /usr/local/bin/intf

cat > /etc/systemd/system/intf.service <<UNIT
[Unit]
Description=intf control plane
After=network-online.target
Wants=network-online.target

[Service]
User=intf
EnvironmentFile=/etc/intf/env
WorkingDirectory=/var/lib/intf
ExecStartPre=/usr/local/bin/intf migrate
ExecStart=/usr/local/bin/intf serve
Restart=always
RestartSec=2
# SIGTERM drains: open requests finish, agents reconnect to the restarted panel.
TimeoutStopSec=35

[Install]
WantedBy=multi-user.target
UNIT

if ! command -v caddy >/dev/null 2>&1; then
  echo "Installing Caddy..."
  apt-get update -q
  apt-get install -y -q debian-keyring debian-archive-keyring apt-transport-https curl gnupg
  curl -1sLf https://dl.cloudsmith.io/public/caddy/stable/gpg.key | gpg --dearmor -o /usr/share/keyrings/caddy-stable-archive-keyring.gpg
  curl -1sLf https://dl.cloudsmith.io/public/caddy/stable/debian.deb.txt > /etc/apt/sources.list.d/caddy-stable.list
  apt-get update -q
  apt-get install -y -q caddy
fi
cat > /etc/caddy/Caddyfile <<CADDY
$DOMAIN {
	reverse_proxy 127.0.0.1:3000
}
CADDY

systemctl daemon-reload
systemctl enable --now intf
systemctl restart intf
systemctl reload caddy || systemctl restart caddy
sleep 2
curl -fsS -o /dev/null http://127.0.0.1:3000/health/ready && echo "intf is ready at https://$DOMAIN"
REMOTE
