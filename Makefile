# Common tasks. `make check` must pass before every commit.
CARGO ?= cargo
DB    ?= storage/intf.db

.PHONY: dev fmt fmt-check lint test check migrate db-reset fe-dev fe-test fe-build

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

# Frontend lands in floor 6 (Deno version pinned in .dvmrc).
fe-dev fe-test fe-build:
	@echo "$@: frontend arrives in floor 6" >&2; exit 1
