# The one interface for people, agents and CI. `make help` lists it.
.DEFAULT_GOAL := help
.PHONY: help setup build test equivalents soundness layout lint format format-check site check-site validate clean

SIBLINGS ?= ..

help: ## list the targets
	@grep -hE '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  make %-14s %s\n", $$1, $$2}'

setup: ## check the toolchain
	@command -v cargo >/dev/null || { echo "needs Rust: https://rustup.rs"; exit 1; }
	@command -v cobc >/dev/null || { echo "needs GnuCOBOL 3: apt install gnucobol3"; exit 1; }

build: ## build target/release/cobsem
	cargo build --locked --release

test: ## unit tests, equivalent pairs, golden reports, command line
	cargo test --locked

equivalents: ## run both sides of every equivalent pair with GnuCOBOL
	tools/equivalents.sh

soundness: build ## random changes, run with GnuCOBOL (needs crustsmith and cobfront built in $(SIBLINGS))
	CRUSTSMITH=$(SIBLINGS)/crustsmith/target/release/crustsmith COBFRONT=$(SIBLINGS)/cobfront/target/release/cobfront \
	  tools/soundness.py $(SOUNDNESS)

layout: ## src/layout.rs is still cobls's, which cobls checks against cobc
	tools/layout-same.sh $(SIBLINGS)/cobls

lint: ## clippy with warnings as errors
	cargo clippy --locked --all-targets -- -D warnings

format: ## rewrite sources with rustfmt
	cargo fmt

format-check: ## fail if make format would change anything
	cargo fmt --check

site: ## build the Pages site into build/site
	tools/web/build-site.sh

check-site: build site ## the browser build agrees with the command line
	node tools/web/check-site.mjs

validate: format-check lint test equivalents ## everything a pull request needs; run before each one

clean: ## remove build output
	rm -rf build target web/wasm/target
