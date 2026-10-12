# SPDX-License-Identifier: GPL-3.0-or-later
.PHONY: build test lint check schemas

build:
	cargo build --release

schemas:
	mkdir -p target/schemas
	glib-compile-schemas --strict --targetdir=target/schemas data

test: schemas
	cargo test --workspace

lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings

check: lint test
