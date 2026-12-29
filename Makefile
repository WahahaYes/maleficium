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

.PHONY: crate-graph
crate-graph: ## Check what each crate depends on
	sh scripts/crate-graph.sh

# Where the papers' builds go, with the LaTeX format they share.
PAPERS_CACHE ?= /var/tmp/maleficium-papers-cache-$(shell id -u)
BUNDLES := $${CARGO_TARGET_DIR:-target}/papers-bundles
# The reader run: main's bundles, then the folders paper's.
READER := --single $(BUNDLES)/main/single.html --folder $(BUNDLES)/main/folder \
	--folders $(BUNDLES)/folders

.PHONY: test-papers
test-papers: fetch-engine ## Compile, check and export the fixture papers with the engine, read the bundles and articles, score the real papers
	SOURCE_DATE_EPOCH=1764000000 MFW_ENGINE=$$(sh scripts/engine-path.sh) MFW_CACHE_DIR=$(PAPERS_CACHE)/io.github.wahahayes.maleficium \
		cargo test -p mfw-service --test papers -- --ignored
	for b in chromium firefox webkit; do \
		timeout 600 node e2e/reader-run.mjs $(READER) --browser $$b || exit 1; \
		timeout 300 node e2e/article-run.mjs --single $(BUNDLES)/playground/single.html --browser $$b || exit 1; \
		timeout 300 node e2e/article-frame-run.mjs --single $(BUNDLES)/playground/single.html --browser $$b || exit 1; \
	done
	MFW_ENGINE=$$(sh scripts/engine-path.sh) PAPERS_CACHE=$(PAPERS_CACHE) python3 e2e/papers-run.py --brief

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
