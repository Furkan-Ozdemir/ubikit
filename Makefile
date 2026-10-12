# SPDX-License-Identifier: GPL-3.0-or-later
.PHONY: build test lint check schemas

build:
	cargo build --release

schemas:
	mkdir -p target/schemas
	glib-compile-schemas --strict --targetdir=target/schemas data

test: schemas
	cargo test --workspace
	UBIKIT_TEST_BUS=1 dbus-run-session -- cargo test -p ubikitd --test dbus_api -- --test-threads=1

lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings

check: lint test
