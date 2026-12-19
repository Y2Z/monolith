#!/usr/bin/make -f
# Makefile for monolith
#
# lower-case targets run isolated inside Docker/Podman (no host Rust toolchain needed).
# UPPER_CASE targets run directly on the host using the local cargo/rustc installation.

CWD ?= $(CURDIR)

ifeq ($(OS),Windows_NT)
	DOCKER ?= docker
	DOCKER_USER_FLAGS ?=
else
	DOCKER ?= $(if $(shell command -v docker 2>/dev/null),docker,podman)
	ifneq ($(findstring podman,$(DOCKER)),)
		DOCKER_USER_FLAGS ?= --userns=keep-id
	else
		DOCKER_USER_FLAGS ?= --user $(shell id -u):$(shell id -g)
	endif
endif

DOCKER_IMAGE_TAG ?= y2z/monolith:dev
DOCKER_RUNTIME_IMAGE_TAG ?= y2z/monolith
DOCKER_TARGET_VOLUME ?= monolith-target
DOCKER_MOUNT_OPTS ?=

DOCKER_SECURITY_FLAGS := \
	--rm \
	--cap-drop=ALL \
	--security-opt=no-new-privileges \
	--shm-size=512m \
	$(DOCKER_USER_FLAGS)

DOCKER_RUN_RO := $(DOCKER) run $(DOCKER_SECURITY_FLAGS) \
	--network=none \
	-e CARGO_NET_OFFLINE=true \
	-v "$(CWD):/src/monolith:ro$(DOCKER_MOUNT_OPTS)" \
	-v "$(DOCKER_TARGET_VOLUME):/target" \
	$(DOCKER_IMAGE_TAG)

DOCKER_RUN_RW := $(DOCKER) run $(DOCKER_SECURITY_FLAGS) \
	--network=none \
	-e CARGO_NET_OFFLINE=true \
	-v "$(CWD):/src/monolith:rw$(DOCKER_MOUNT_OPTS)" \
	-v "$(DOCKER_TARGET_VOLUME):/target" \
	$(DOCKER_IMAGE_TAG)

DOCKER_RUN_NET := $(DOCKER) run $(DOCKER_SECURITY_FLAGS) \
	-v "$(CWD):/src/monolith:rw$(DOCKER_MOUNT_OPTS)" \
	-v "$(DOCKER_TARGET_VOLUME):/target" \
	$(DOCKER_IMAGE_TAG)

.DEFAULT_GOAL := help

help: ## Show available targets
	@for ML in $(MAKEFILE_LIST); do \
		grep -E '^[a-zA-Z0-9_-]+:.*?## .*$$' $$ML | sort | awk 'BEGIN {FS = ":.*?## "}; {printf "\033[36m%-24s\033[0m %s\n", $$1, $$2}'; \
	done
.PHONY: help

# ---------------------------------------------------------------------------
# Container (Docker/Podman) targets — isolated, no host cargo/rustc required
# ---------------------------------------------------------------------------

create-image: ## Build the isolated dev container image (pre-fetches crates)
	@$(DOCKER) build --target dev -t $(DOCKER_IMAGE_TAG) .
.PHONY: create-image

docker-image: ## Build the minimal runnable monolith container image
	@$(DOCKER) build -t $(DOCKER_RUNTIME_IMAGE_TAG) .
.PHONY: docker-image

all: build build-gui ## Build both CLI and unified CLI+GUI binaries in a container
.PHONY: all

build: create-image ## Build CLI binary offline in a container
	@$(DOCKER_RUN_RO) make BUILD
.PHONY: build

build-gui: create-image ## Build unified CLI+GUI binary offline in a container
	@$(DOCKER_RUN_RO) make BUILD_GUI
.PHONY: build-gui

build-release: create-image ## Build release binary offline in a container
	@$(DOCKER_RUN_RO) make BUILD_RELEASE
.PHONY: build-release

clean: create-image ## Clean build artifacts inside the container target volume
	@$(DOCKER_RUN_RO) make CLEAN
.PHONY: clean

format: create-image ## Format source code offline in a container
	@$(DOCKER_RUN_RW) make FORMAT
.PHONY: format

format-check: create-image ## Check code formatting offline in a container
	@$(DOCKER_RUN_RO) make FORMAT_CHECK
.PHONY: format-check

lint: create-image ## Run clippy --fix offline in a container
	@$(DOCKER_RUN_RW) make LINT
.PHONY: lint

lint-check: create-image ## Run all clippy checks (CLI + GUI) offline in a container
	@$(DOCKER_RUN_RO) make LINT_CHECK LINT_CHECK_GUI
.PHONY: lint-check

man-check: create-image ## Lint man/monolith.1 offline in a container
	@$(DOCKER_RUN_RO) make MAN_CHECK
.PHONY: man-check

shell: create-image ## Open an offline interactive shell in the dev container
	@$(DOCKER) run -it $(DOCKER_SECURITY_FLAGS) \
		--network=none \
		-e CARGO_NET_OFFLINE=true \
		-v "$(CWD):/src/monolith:rw$(DOCKER_MOUNT_OPTS)" \
		-v "$(DOCKER_TARGET_VOLUME):/target" \
		$(DOCKER_IMAGE_TAG) bash
.PHONY: shell

test: create-image ## Run unit, CLI, and Firefox browser tests offline in a container
	@$(DOCKER_RUN_RO) make TEST
.PHONY: test

test-no-browser: create-image ## Run tests without browser support offline in a container
	@$(DOCKER_RUN_RO) make TEST_NO_BROWSER
.PHONY: test-no-browser

update-lock-file: create-image ## Update Cargo.lock inside a container (uses network)
	@$(DOCKER_RUN_NET) make UPDATE_LOCK_FILE
.PHONY: update-lock-file

# ---------------------------------------------------------------------------
# Host targets — run directly with the local cargo/rustc installation
# ---------------------------------------------------------------------------

ALL: BUILD BUILD_GUI ## Build both CLI and unified CLI+GUI binaries (host)
.PHONY: ALL

BUILD: ## Build CLI binary (host)
	@cargo build --locked
.PHONY: BUILD

BUILD_GUI: ## Build unified CLI+GUI binary (host)
	@cargo build --locked --features="gui"
.PHONY: BUILD_GUI

BUILD_RELEASE: ## Build release CLI binary (host)
	@cargo build --release --locked
.PHONY: BUILD_RELEASE

CLEAN: ## Clean build artifacts (host)
	@cargo clean
.PHONY: CLEAN

FORMAT: ## Format source code (host)
	@cargo fmt --all --
.PHONY: FORMAT

FORMAT_CHECK: ## Check code formatting (host)
	@cargo fmt --all -- --check
.PHONY: FORMAT_CHECK

INSTALL: ## Install monolith via cargo (host)
	@cargo install --force --locked --path .
.PHONY: INSTALL

LINT: ## Run clippy --fix (host)
	@cargo clippy --fix --allow-dirty --allow-staged
.PHONY: LINT

LINT_CHECK: ## Run CLI clippy checks (host)
	@cargo clippy --all-targets --locked -- -D warnings
	@cargo clippy --all-targets --locked --no-default-features --features cli -- -D warnings
.PHONY: LINT_CHECK

LINT_CHECK_GUI: ## Run GUI clippy checks (host)
	@cargo clippy --all-targets --locked --features gui -- -D warnings
	@cargo clippy --all-targets --locked --no-default-features --features gui -- -D warnings
.PHONY: LINT_CHECK_GUI

MAN_CHECK: ## Lint man/monolith.1 (host)
	@mandoc -Tlint -Wstyle man/monolith.1
.PHONY: MAN_CHECK

TEST: ## Run full test suite (host)
	@cargo test --locked --no-fail-fast
.PHONY: TEST

TEST_NO_BROWSER: ## Run tests without browser support (host)
	@cargo test --locked --no-default-features --features cli --test mod
.PHONY: TEST_NO_BROWSER

UNINSTALL: ## Uninstall monolith via cargo (host)
	@cargo uninstall
.PHONY: UNINSTALL

UPDATE_LOCK_FILE: ## Update Cargo.lock (host)
	@cargo update
.PHONY: UPDATE_LOCK_FILE
