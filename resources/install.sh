#!/bin/sh
# intf agent installer, served by the panel at /install.sh.
#   curl -fsSL https://panel.example/install.sh | sudo sh -s -- --join join_... --name pi-4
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
  Darwin) OS=darwin ;;
  *) echo "unsupported OS: $(uname -s)" >&2; exit 1 ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) ARCH=amd64 ;;
  aarch64 | arm64) ARCH=arm64 ;;
  *) echo "unsupported CPU: $(uname -m) (agents exist for amd64 and arm64)" >&2; exit 1 ;;
esac
[ "$OS-$ARCH" != darwin-amd64 ] || { echo "unsupported: Intel Macs (Apple silicon only)" >&2; exit 1; }
KIND=linux
if [ "$OS" = darwin ]; then
  KIND=mac
elif grep -qi "raspberry pi" /proc/device-tree/model 2>/dev/null; then
  KIND=raspberry-pi
fi

if [ "$OS" = linux ]; then
  command -v wg >/dev/null 2>&1 || { echo "install WireGuard tools first: apt install wireguard-tools" >&2; exit 1; }
  export INTF_DRIVER=linux
else
  PATH="$PATH:/opt/homebrew/bin:/usr/local/bin"
  for tool in wg wireguard-go; do
    command -v "$tool" >/dev/null 2>&1 || { echo "install WireGuard first: brew install wireguard-go wireguard-tools" >&2; exit 1; }
  done
  export INTF_DRIVER=macos
fi

echo "Downloading the agent ($OS-$ARCH)..."
curl -fsSL "$SERVER/agent/$OS-$ARCH/intf-agent" -o /usr/local/bin/intf-agent.new
WANT="$(curl -fsSL "$SERVER/agent/$OS-$ARCH/intf-agent.sha256")"
if command -v sha256sum >/dev/null 2>&1; then
  GOT="$(sha256sum /usr/local/bin/intf-agent.new | cut -d' ' -f1)"
else
  GOT="$(shasum -a 256 /usr/local/bin/intf-agent.new | cut -d' ' -f1)"
fi
if [ "$GOT" != "$WANT" ]; then
  rm -f /usr/local/bin/intf-agent.new
  echo "the downloaded agent doesn't match its sha256; not installing it" >&2
  exit 1
fi
chmod 0755 /usr/local/bin/intf-agent.new
mv /usr/local/bin/intf-agent.new /usr/local/bin/intf-agent

mkdir -p /var/lib/intf
chmod 0700 /var/lib/intf
echo "Joining as $NAME..."
# Exit 3: joined, but the mesh isn't up yet (UDP to the hub blocked, or WireGuard didn't
# start). Install the service anyway: it keeps trying, and the machine comes online by itself.
JOINED=0
INTF_JOIN_TOKEN="$TOKEN" /usr/local/bin/intf-agent join --server "$SERVER" --name "$NAME" --kind "$KIND" --exit || JOINED=$?
[ "$JOINED" -eq 0 ] || [ "$JOINED" -eq 3 ] || exit "$JOINED"

if [ "$OS" = linux ] && command -v systemctl >/dev/null 2>&1; then
  cat > /etc/systemd/system/intf-agent.service <<UNIT
[Unit]
Description=intf agent
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/usr/local/bin/intf-agent run
Environment=INTF_DRIVER=linux
Environment=INTF_TERMINAL_USERS=${INTF_TERMINAL_USERS:-}
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
UNIT
  systemctl daemon-reload
  systemctl enable --now intf-agent
  echo "Done: the agent runs as the intf-agent service."
elif [ "$OS" = darwin ]; then
  PLIST=/Library/LaunchDaemons/dev.intf.agent.plist
  cat > "$PLIST" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>dev.intf.agent</string>
  <key>ProgramArguments</key><array><string>/usr/local/bin/intf-agent</string><string>run</string></array>
  <key>EnvironmentVariables</key><dict>
    <key>INTF_DRIVER</key><string>macos</string>
    <key>INTF_TERMINAL_USERS</key><string>${INTF_TERMINAL_USERS:-}</string>
    <key>PATH</key><string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
</dict>
</plist>
PLIST
  launchctl bootout system "$PLIST" 2>/dev/null || true
  launchctl bootstrap system "$PLIST"
  echo "Done: the agent runs as the dev.intf.agent launch daemon."
else
  echo "Joined. Start it with: sudo /usr/local/bin/intf-agent run"
fi
if [ "$JOINED" -eq 3 ]; then
  echo "Installed, but the mesh isn't up yet (see the error above). The agent keeps trying." >&2
  exit 3
fi
