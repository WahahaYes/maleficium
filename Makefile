# Local equivalents of the CI checks. `make check` is the full local gate:
# the crate graph, every prek hook on every file, then the full npm check
# (types, lint, format, cargo fmt and clippy over the whole workspace, app
# included).
SHELL := /bin/bash
.DEFAULT_GOAL := help

##@ Checks

.PHONY: check
check: crate-graph ## Check the crate graph, run prek on all files, then the full npm check gate
	prek run --all-files --show-diff-on-failure
	npm run check

.PHONY: test
test: ## Run the tests with the real engine and TeX files (make fetch-engine first)
	sh scripts/test.sh

.PHONY: test-page
test-page: ## Test the exported page in three browsers (npx playwright install first)
	sh scripts/test-page.sh

.PHONY: test-window
test-window: ## Test the app's window (needs webkitgtk-webdriver and xvfb; Linux)
	sh scripts/test-window.sh

.PHONY: test-package
test-package: ## Test the packages in out/ (sh scripts/package.sh builds them)
	sh scripts/test-package.sh

.PHONY: crate-graph
crate-graph: ## Check what each crate depends on
	sh scripts/crate-graph.sh

##@ Engine

.PHONY: fetch-engine
fetch-engine: ## Put the engine and format dumps in place from the engine release (no build)
	sh scripts/fetch-engine.sh

.PHONY: build-engine
build-engine: ## Build the engine and format dumps from source (36-65 min, a few GB of RAM)
	sh scripts/build-engine.sh

##@ Help

.PHONY: help
help: ## Show this help message
	@awk 'BEGIN {FS = ":.*?## "}; /^##@ / {printf "\n\033[1m%s\033[0m\n", substr($$0, 5)}; /^[a-zA-Z_-]+:.*?## / {printf "  \033[36m%-18s\033[0m %s\n", $$1, $$2}' $(MAKEFILE_LIST)
