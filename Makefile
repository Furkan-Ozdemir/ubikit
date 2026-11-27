# SPDX-License-Identifier: GPL-3.0-or-later
.PHONY: build test lint check schemas test-extension test-python pot locale check-po install uninstall install-helper uninstall-helper deb nested-shell smoke-audio

build:
	cargo build --release

schemas:
	mkdir -p target/schemas
	glib-compile-schemas --strict --targetdir=target/schemas data

test: schemas
	cargo test --workspace
	dbus-run-session -- sh -c 'UBIKIT_TEST_BUS="$$DBUS_SESSION_BUS_ADDRESS" cargo test -p ubikitd --test dbus_api --test dbus_monitor --test dbus_clipboard --test dbus_tools -- --test-threads=1'
	dbus-run-session -- sh -c 'UBIKIT_TEST_BUS="$$DBUS_SESSION_BUS_ADDRESS" cargo test -p ubikit-helper --test helper_bus -- --test-threads=1'

node_modules: package.json
	npm install
	touch node_modules

lint: node_modules
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings
	npx --no-install eslint extension tests/extension

# Local VFS only: gjs loads files through GIO, which would otherwise start
# gvfs (and its FUSE mount) on whatever session bus the tests run under.
test-extension: export GIO_USE_VFS = local
test-extension:
	gjs -m tests/extension/run.js
	for f in tests/extension/*.test.js; do \
		[ -e "$$f" ] || continue; \
		gjs -m "$$f" || exit 1; \
	done

test-python:
	PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tests/nautilus

check: lint test test-extension test-python check-po

# Optional: exercises PulseBackend against this session's pipewire-pulse.
smoke-audio:
	UBIKIT_AUDIO_SMOKE=1 cargo test -p ubikitd real_pipewire_smoke -- --nocapture --test-threads=1

RUST_I18N := $(filter %.rs,$(shell cat po/POTFILES))
JS_I18N := $(filter %.js,$(shell cat po/POTFILES))
PY_I18N := $(filter %.py,$(shell cat po/POTFILES))
DESKTOP_I18N := $(filter %.desktop.in,$(shell cat po/POTFILES))
LINGUAS := $(shell cat po/LINGUAS)

# Ubuntu 24.04 ships gettext 0.21 without a Rust parser; the C lexer reads
# our simple string literals correctly but warns about every Rust lifetime
# or char literal ("unterminated character constant"). Only that benign
# warning is filtered; xgettext's exit status is kept, and
# po/check-extraction.sh guards against silently dropped msgids.
# A template that differs only in its POT-Creation-Date is not written, so
# `make check` leaves the tree clean.
pot:
	err="$$(mktemp)"; \
	xgettext --from-code=UTF-8 --package-name=ubikit --language=C \
		--keyword=gettext --keyword=n_ -o po/ubikit.pot.new $(RUST_I18N) 2>"$$err"; \
	status=$$?; \
	grep -v 'warning: unterminated character constant' "$$err" >&2 || true; \
	rm -f "$$err"; \
	if [ $$status -ne 0 ]; then rm -f po/ubikit.pot.new; fi; \
	exit $$status
	xgettext --from-code=UTF-8 --language=JavaScript --keyword=_ -j -o po/ubikit.pot.new $(JS_I18N) \
		|| { rm -f po/ubikit.pot.new; exit 1; }
	if [ -n "$(PY_I18N)" ]; then \
		xgettext --from-code=UTF-8 --language=Python --keyword=_ --keyword=ngettext:1,2 -j \
			-o po/ubikit.pot.new $(PY_I18N) || { rm -f po/ubikit.pot.new; exit 1; }; \
	fi
	xgettext --from-code=UTF-8 --language=Desktop -j -o po/ubikit.pot.new $(DESKTOP_I18N) \
		|| { rm -f po/ubikit.pot.new; exit 1; }
	if [ -f po/ubikit.pot ] && diff -q -I '^"POT-Creation-Date: ' po/ubikit.pot po/ubikit.pot.new >/dev/null; then \
		rm po/ubikit.pot.new; \
	else \
		mv po/ubikit.pot.new po/ubikit.pot; \
	fi

locale:
	for lang in $(LINGUAS); do \
		mkdir -p target/locale/$$lang/LC_MESSAGES && \
		msgfmt --check -o target/locale/$$lang/LC_MESSAGES/ubikit.mo po/$$lang.po || exit 1; \
	done
	msgfmt --desktop --template=data/io.github.furkan.Ubikit.desktop.in -d po \
		-o target/locale/io.github.furkan.Ubikit.desktop.in

check-po: pot
	po/check-extraction.sh
	for lang in $(LINGUAS); do \
		msgmerge --quiet --update --backup=none po/$$lang.po po/ubikit.pot || exit 1; \
		stats="$$(LC_ALL=C msgfmt --check --statistics -o /dev/null po/$$lang.po 2>&1)"; \
		echo "$$lang: $$stats"; \
		case "$$stats" in *untranslated*|*fuzzy*) echo "po/$$lang.po is incomplete" >&2; exit 1;; esac; \
	done

install: build locale
	./packaging/install.sh

uninstall:
	./packaging/uninstall.sh

# Installs the administrator helper system-wide (/usr/local) without a grant.
install-helper: build
	sudo ./target/release/ubikit-privileged-helper --self-install

uninstall-helper:
	sudo /usr/local/libexec/ubikit/ubikit-privileged-helper --self-uninstall

deb: build locale
	./packaging/deb-assets.sh
	cargo deb -p ubikitd --no-build

nested-shell:
	MUTTER_DEBUG_DUMMY_MODE_SPECS=1280x800 dbus-run-session -- sh -c \
		'echo "Nested session bus: $$DBUS_SESSION_BUS_ADDRESS"; exec gnome-shell --nested --wayland'
