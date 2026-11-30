# Common tasks. Before a commit: fmt-check, lint and the tests that cover the change.
CARGO ?= cargo
DB    ?= storage/intf.db

.PHONY: agents agent-mac release deploy image test-pg dev up fmt fmt-check lint test check migrate db-reset key types fe-install fe-dev fe-preview fe-check fe-test fe-build

dev: ## Run the control plane
	APP_ENV=$${APP_ENV:-development} $(CARGO) run --bin intf -- serve

# Vite and the panel in one terminal. Ctrl-C stops both.
up: fe-install
	@trap 'kill 0' INT TERM EXIT; \
	deno task dev & \
	APP_ENV=$${APP_ENV:-development} $(CARGO) run --bin intf -- serve & \
	wait

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all -- --check

lint:
	$(CARGO) clippy --workspace --all-targets -- -D warnings

test:
	$(CARGO) test --workspace

check: fmt-check lint test

# The store and server suites again, on Postgres (one fresh database per test, named intf_t_…; old ones
# are dropped first). Local Postgres 18: see .tinker/progress.md, or any server you can reach.
PG_TEST_URL ?= postgres://intf@127.0.0.1:5432/intf_test
PSQL ?= $(shell command -v psql || echo /opt/homebrew/opt/libpq/bin/psql)
test-pg:
	@$(PSQL) "$(PG_TEST_URL)" -tAc "SELECT 'DROP DATABASE ' || datname || ';' FROM pg_database WHERE datname LIKE 'intf_t_%'" | $(PSQL) "$(PG_TEST_URL)" -q
	TEST_DATABASE_URL=$(PG_TEST_URL) $(CARGO) test -p store -p server

migrate:
	$(CARGO) run --bin intf -- migrate

db-reset:
	rm -f $(DB) $(DB)-wal $(DB)-shm
	$(MAKE) migrate

# One APP_KEY line in .env; every other line is kept as is. An existing key is kept unless
# FORCE=1: a new key signs everyone out and loses data encrypted with the old one.
key:
	@test -f .env || cp .env.example .env
	@KEY=$$(sed -n 's/^APP_KEY=\(..*\)$$/\1/p' .env | tail -1); \
	if [ -n "$$KEY" ] && [ -z "$(FORCE)" ]; then echo "Kept the APP_KEY in .env (FORCE=1 makes a new one)."; \
	else KEY=$$(openssl rand -base64 32); echo "Wrote a new APP_KEY to .env."; fi; \
	awk -v k="$$KEY" '/^APP_KEY=/ { if (!done) print "APP_KEY=" k; done = 1; next } { print } END { if (!done) print "APP_KEY=" k }' .env > .env.tmp \
	&& mv .env.tmp .env && chmod 600 .env

# Page prop types for the UI, from the Rust structs (ts-rs). Run after changing a view struct.
types:
	rm -f resources/js/types/*.ts
	$(CARGO) test -p domain -p server --lib export_bindings > /dev/null

# Agent binaries the panel serves to /install.sh: public/agent/<os>-<arch>/intf-agent plus its
# sha256. Linux builds are static (musl) through cargo-zigbuild:
#   brew install zig && cargo install cargo-zigbuild --locked
#   rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
define publish-agent
mkdir -p public/agent/$(1)
cp target/$(2)/release/intf-agent public/agent/$(1)/intf-agent
cd public/agent/$(1) && shasum -a 256 intf-agent | cut -d' ' -f1 > intf-agent.sha256
endef

agents:
	$(CARGO) zigbuild --release -p agent --bin intf-agent --target x86_64-unknown-linux-musl
	$(CARGO) zigbuild --release -p agent --bin intf-agent --target aarch64-unknown-linux-musl
	$(call publish-agent,linux-amd64,x86_64-unknown-linux-musl)
	$(call publish-agent,linux-arm64,aarch64-unknown-linux-musl)

# The panel for a Linux server, with the UI, the agents and the config inside: one static
# file. The UI and agents are built first so the binary carries them.
release: fe-build agents
	$(CARGO) zigbuild --release -p server --bin intf --target x86_64-unknown-linux-musl
	@ls -lh target/x86_64-unknown-linux-musl/release/intf

# Install or update intf on a server: make deploy HOST=203.0.113.10 DOMAIN=intf.example.com
deploy: release
	@test -n "$(HOST)" -a -n "$(DOMAIN)" || { echo "usage: make deploy HOST=<ip or name> DOMAIN=<domain>"; exit 2; }
	scripts/deploy.sh $(HOST) $(DOMAIN)

# The release binary in an image, for App Platform: make image IMAGE=registry.digitalocean.com/<registry>/intf
# then docker push it (doctl registry login first). Only packages the binary.
IMAGE ?= intf:$(shell git rev-parse --short HEAD)
image: release
	docker build --platform linux/amd64 -f scripts/image.Dockerfile -t $(IMAGE) target/x86_64-unknown-linux-musl/release

# Built natively: run on an Apple silicon Mac.
agent-mac:
	$(CARGO) build --release -p agent --bin intf-agent --target aarch64-apple-darwin
	$(call publish-agent,darwin-arm64,aarch64-apple-darwin)

# Frontend: Vue + Inertia through Deno (version pinned in .dvmrc); no separate Node.
fe-install:
	deno install

# Vite dev server; `make dev` in another terminal picks it up through public/hot.
fe-dev: fe-install
	deno task dev

# Every page with sample data, no backend.
fe-preview: fe-install
	deno task preview

fe-check: fe-install
	deno task check

fe-test: fe-install
	deno task test

# public/build and its manifest, which the server reads.
fe-build: fe-install
	deno task build
