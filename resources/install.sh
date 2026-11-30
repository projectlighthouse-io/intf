#!/bin/sh
# intf agent installer, served by the panel at /install.sh.
#   curl -fsSL https://panel.example/install.sh | sudo sh -s -- --join join_… --name pi-4
# Installs /usr/local/bin/intf-agent from this panel, joins the pool, and runs the agent
# under systemd. Set INTF_TERMINAL_USERS (e.g. "sam") first to allow web terminals.
set -eu

SERVER="__SERVER__"
TOKEN=""
NAME="$(hostname -s 2>/dev/null || hostname)"

while [ $# -gt 0 ]; do
  case "$1" in
    --join) TOKEN="$2"; shift 2 ;;
    --name) NAME="$2"; shift 2 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done
[ -n "$TOKEN" ] || { echo "usage: install.sh --join <token> [--name <name>]" >&2; exit 2; }
[ "$(id -u)" -eq 0 ] || { echo "run as root (sudo)" >&2; exit 1; }

case "$(uname -s)" in
  Linux) OS=linux ;;
  Darwin) OS=macos ;;
  *) echo "unsupported OS: $(uname -s)" >&2; exit 1 ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) ARCH=x86_64 ;;
  aarch64 | arm64) ARCH=aarch64 ;;
  armv7l) ARCH=armv7 ;;
  *) echo "unsupported CPU: $(uname -m)" >&2; exit 1 ;;
esac
KIND=linux
if [ "$OS" = macos ]; then
  KIND=mac
elif grep -qi "raspberry pi" /proc/device-tree/model 2>/dev/null; then
  KIND=raspberry-pi
fi

if [ "$OS" = linux ]; then
  command -v wg >/dev/null 2>&1 || { echo "install WireGuard tools first: apt install wireguard-tools" >&2; exit 1; }
fi

echo "Downloading the agent ($OS/$ARCH)…"
curl -fsSL "$SERVER/agent/intf-agent-$OS-$ARCH" -o /usr/local/bin/intf-agent.new
chmod 0755 /usr/local/bin/intf-agent.new
mv /usr/local/bin/intf-agent.new /usr/local/bin/intf-agent

mkdir -p /var/lib/intf
chmod 0700 /var/lib/intf
echo "Joining as $NAME…"
INTF_JOIN_TOKEN="$TOKEN" /usr/local/bin/intf-agent join --server "$SERVER" --name "$NAME" --kind "$KIND" --exit

if [ "$OS" = linux ] && command -v systemctl >/dev/null 2>&1; then
  cat > /etc/systemd/system/intf-agent.service <<UNIT
[Unit]
Description=intf agent
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/usr/local/bin/intf-agent run
Environment=INTF_TERMINAL_USERS=${INTF_TERMINAL_USERS:-}
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
UNIT
  systemctl daemon-reload
  systemctl enable --now intf-agent
  echo "Done: the agent runs as the intf-agent service."
else
  echo "Joined. Start it with: sudo /usr/local/bin/intf-agent run"
fi
