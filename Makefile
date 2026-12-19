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

# The TeX bundle cache the papers share; point it at a warm one to skip downloads.
PAPERS_CACHE ?= /var/tmp/maleficium-papers-cache-$(shell id -u)
BUNDLES := $${CARGO_TARGET_DIR:-target}/papers-bundles
# The reader run: main's bundles, then the papers its cells drive by name.
# The embed ports are fixed (html-origins.tex names them): two runs at once collide.
READER := --single $(BUNDLES)/main/single.html --folder $(BUNDLES)/main/folder \
	--custom-proof $(BUNDLES)/runtime/single.html --custom-proof-bad $(BUNDLES)/runtime-bad/single.html \
	--kit-single $(BUNDLES)/kit/single.html --kit-folder $(BUNDLES)/kit/folder \
	--params-single $(BUNDLES)/params/single.html --params-folder $(BUNDLES)/params/folder \
	--extends-proof $(BUNDLES)/extends/single.html \
	--video-single $(BUNDLES)/video/single.html --video-folder $(BUNDLES)/video/folder \
	--embed-single $(BUNDLES)/html-origins/single.html --embed-folder $(BUNDLES)/html-origins/folder \
	--embed-ports 47601,47602,47603 --cert $(BUNDLES)/tls.pem --key $(BUNDLES)/tls.key

.PHONY: test-papers
test-papers: fetch-engine ## Compile, check and export the fixture papers with the engine, read the bundles and articles, score the real papers
	SOURCE_DATE_EPOCH=1764000000 MFW_ENGINE=$$(sh scripts/engine-path.sh) MFW_CACHE_DIR=$(PAPERS_CACHE)/io.github.wahahayes.maleficium \
		cargo test -p maleficium-core --test papers -- --ignored
	openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=127.0.0.1 -addext subjectAltName=IP:127.0.0.1 \
		-keyout $(BUNDLES)/tls.key -out $(BUNDLES)/tls.pem
	for b in chromium firefox webkit; do \
		timeout 600 node e2e/reader-run.mjs $(READER) --browser $$b || exit 1; \
		timeout 400 node e2e/wasm-cells.mjs --proof $(BUNDLES)/wasm/single.html --browser $$b || exit 1; \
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
