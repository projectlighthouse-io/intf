# Common tasks. Before a commit: fmt-check, lint and the tests that cover the change.
CARGO ?= cargo
DB    ?= storage/intf.db

.PHONY: dev fmt fmt-check lint test check migrate db-reset types fe-install fe-dev fe-preview fe-check fe-test fe-build

dev: ## Run the control plane
	APP_ENV=$${APP_ENV:-development} $(CARGO) run --bin intf -- serve

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all -- --check

lint:
	$(CARGO) clippy --workspace --all-targets -- -D warnings

test:
	$(CARGO) test --workspace

check: fmt-check lint test

migrate:
	$(CARGO) run --bin intf -- migrate

db-reset:
	rm -f $(DB) $(DB)-wal $(DB)-shm
	$(MAKE) migrate

# Page prop types for the UI, from the Rust structs (ts-rs). Run after changing a view struct.
types:
	rm -f resources/js/types/*.ts
	$(CARGO) test -p domain -p server --lib export_bindings > /dev/null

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
