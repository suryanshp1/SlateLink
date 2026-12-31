.PHONY: help build test check fmt fmt-check lint app dmg verify bench clean

help: ## Show available make targets
	@grep -E '^[a-zA-Z_-]+:.*?## .*$$' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*?## "}; {printf "  \033[36m%-12s\033[0m %s\n", $$1, $$2}'

build: ## Build Rust workspace in release mode
	MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release

test: ## Run Rust unit tests
	cargo test

fmt: ## Format Rust code
	cargo fmt

fmt-check: ## Check Rust formatting
	cargo fmt --check

lint: ## Run Clippy across all targets
	cargo clippy --all-targets

lint-strict: ## Run Clippy denying all warnings
	cargo clippy --all-targets -- -D warnings

check: lint test ## Run clippy and unit tests

app: ## Build native macOS dist/SlateLink.app bundle
	./scripts/build-app.sh

dmg: ## Package dist/SlateLink-<version>-arm64.dmg (+ .sha256)
	./scripts/package-dmg.sh

verify: ## Run end-to-end verification script
	./scripts/verify-e2e.sh

bench: ## Run HTTP RTT and host RSS benchmark
	./scripts/benchmark.sh

clean: ## Remove build and packaging artifacts
	cargo clean
	rm -rf mac-shell/.build dist
