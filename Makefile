# Local equivalents of the CI checks. `make check` is the full local gate:
# every prek hook on every file, then the full npm check (lint, format, types,
# vitest, cargo fmt/clippy/test over the whole workspace, app included).
# test-rust and test-native run what build.yml's rust and native jobs run;
# neither needs WebKit or the engine.
SHELL := /bin/bash
.DEFAULT_GOAL := help

##@ Checks

.PHONY: check
check: ## Run prek on all files, then the full npm check gate
	prek run --all-files --show-diff-on-failure
	npm run check

.PHONY: test-rust
test-rust: ## Build the fake engine, then cargo test the default members
	cargo build -p maleficium-core --bin fake-engine
	cargo test

.PHONY: test-native
test-native: ## The per-OS tests: core's cargo test and the path vitest files
	cargo build -p maleficium-core --bin fake-engine
	cargo test -p maleficium-core
	npm run test:paths

##@ Help

.PHONY: help
help: ## Show this help message
	@awk 'BEGIN {FS = ":.*?## "}; /^##@ / {printf "\n\033[1m%s\033[0m\n", substr($$0, 5)}; /^[a-zA-Z_-]+:.*?## / {printf "  \033[36m%-18s\033[0m %s\n", $$1, $$2}' $(MAKEFILE_LIST)
