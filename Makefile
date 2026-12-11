# Terrastead local stack.
#   make up       start the platform (infra, then init jobs, then app and data)
#   make init     make up, then the heavy world jobs
#   make world    registry import and map build
#   make down     stop the stack; volumes are kept
#   make reset    stop the stack and delete volumes, after confirmation

COMPOSE := docker compose
PROFILES := --profile init --profile world --profile app --profile data --profile obs --profile search --profile sim

.DEFAULT_GOAL := up

.PHONY: up init world down reset logs psql nats fmt lint test test-db test-db-sql obs sim db-roles

up:
	@if [ ! -f .env ]; then cp .env.example .env; echo "created .env from .env.example"; fi
	$(COMPOSE) up -d --build
	@echo "== init: migrate =="
	@$(COMPOSE) --profile init up -d --build migrate || echo "migrate did not build (expected until the migrate image can be built)"
	@$(COMPOSE) wait migrate || echo "migrate did not succeed (expected until db/migrations exists)"
	@echo "== init: config-publish =="
	@$(COMPOSE) --profile init up -d --build config-publish || echo "config-publish did not build (expected until T04 configctl exists)"
	@$(COMPOSE) wait config-publish || echo "config-publish did not succeed (expected until T04 configctl exists)"
	@echo "== init: geoip (DB-IP city lite for /geo; skipped offline) =="
	@$(COMPOSE) --profile init run --rm geoip || echo "geoip did not run (the API falls back to the featured city)"
	@echo "== app and data =="
	@$(COMPOSE) --profile app --profile data up -d --build || echo "app/data did not start (expected until later tasks land)"
	@echo "game:    http://localhost:$${PORT:-8091}"
	@echo "mailpit: http://localhost:8025"

world:
	@echo "== world: registry-import (downloads the OSM extract; this can take a long time) =="
	$(COMPOSE) --profile world up -d --build registry-import
	$(COMPOSE) wait registry-import
	@echo "== world: mapbuild =="
	$(COMPOSE) --profile world up -d --build mapbuild
	$(COMPOSE) wait mapbuild
	@echo "world jobs finished"

init: up world

down:
	$(COMPOSE) $(PROFILES) down --remove-orphans

reset:
	@printf '%s' "This deletes local volumes (database, NATS, object storage, caches). Type yes to continue: "; \
	read ans; \
	if [ "$$ans" = "yes" ]; then \
		$(COMPOSE) $(PROFILES) down -v --remove-orphans; \
	else \
		echo "aborted"; \
		exit 1; \
	fi

logs:
	$(COMPOSE) $(PROFILES) logs -f --tail=200 $(s)

psql:
	$(COMPOSE) exec -it postgres psql -U terra_app -d terra

nats:
	$(COMPOSE) run --rm -it --no-deps --entrypoint /bin/sh nats-init

fmt:
	cargo fmt --all

lint:
	./tools/check-no-sql.sh
	cargo clippy --workspace --all-targets -- -D warnings
	@paths=services; \
	if [ -d tools ]; then paths="$$paths tools"; fi; \
	ruff check $$paths

test:
	cargo test --workspace

test-db:
	@set -a; [ -f .env ] && . ./.env; set +a; \
	DATABASE_URL="postgres://terra_app:$${TERRA_APP_PASSWORD}@127.0.0.1:5432/$${POSTGRES_DB}" \
		cargo test --workspace -- --ignored

test-db-sql:
	@set -e; \
	found=0; \
	for f in db/tests/*.sql; do \
		[ -f "$$f" ] || continue; \
		found=1; \
		echo "== $$f"; \
		{ echo "BEGIN;"; cat "$$f"; echo "ROLLBACK;"; } \
			| $(COMPOSE) exec -T postgres psql -v ON_ERROR_STOP=1 -U terra_migrate -d terra; \
	done; \
	if [ "$$found" -eq 0 ]; then echo "no db/tests/*.sql"; fi

obs:
	@if [ ! -f .env ]; then cp .env.example .env; fi
	$(COMPOSE) --profile obs up -d

# The report lands in ./tools/sim/out on the host (mounted at /out).
sim:
	@mkdir -p tools/sim/out
	$(COMPOSE) --profile sim run --rm --user "$$(id -u):$$(id -g)" sim $(or $(args),$(SIM_ARGS))

# Re-apply roles, extensions and grants to an existing database (the init
# script only runs automatically on an empty volume). Idempotent.
db-roles:
	$(COMPOSE) exec -T postgres bash /docker-entrypoint-initdb.d/01-roles.sh
