# SPDX-License-Identifier: GPL-3.0-or-later
.PHONY: build test lint check

build:
	cargo build --release

test:
	cargo test --workspace

lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings

check: lint test
