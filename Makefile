# SPDX-License-Identifier: GPL-3.0-or-later
.PHONY: build test lint check schemas test-extension install uninstall nested-shell

build:
	cargo build --release

schemas:
	mkdir -p target/schemas
	glib-compile-schemas --strict --targetdir=target/schemas data

test: schemas
	cargo test --workspace
	UBIKIT_TEST_BUS=1 dbus-run-session -- cargo test -p ubikitd --test dbus_api -- --test-threads=1

node_modules: package.json
	npm install
	touch node_modules

lint: node_modules
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings
	npx --no-install eslint extension tests/extension

test-extension:
	gjs -m tests/extension/run.js

check: lint test test-extension

install: build
	./packaging/install.sh

uninstall:
	./packaging/uninstall.sh

nested-shell:
	MUTTER_DEBUG_DUMMY_MODE_SPECS=1280x800 dbus-run-session -- sh -c \
		'echo "Nested session bus: $$DBUS_SESSION_BUS_ADDRESS"; exec gnome-shell --nested --wayland'
