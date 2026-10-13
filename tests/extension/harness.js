// SPDX-License-Identifier: GPL-3.0-or-later
// Shared harness for the standalone tests/extension/*.test.js files.
// Each file imports it, calls test() for each case and done() at the end.
/* global TextDecoder */
import GLib from 'gi://GLib';
import System from 'system';

let failures = 0;

export function test(name, fn) {
    try {
        fn();
        print(`ok - ${name}`);
    } catch (e) {
        failures++;
        printerr(`FAIL - ${name}: ${e.message}`);
    }
}

export function eq(actual, expected) {
    const a = JSON.stringify(actual);
    const b = JSON.stringify(expected);
    if (a !== b)
        throw new Error(`expected ${b}, got ${a}`);
}

export function ok(condition, message = 'expected true') {
    if (!condition)
        throw new Error(message);
}

/** Reads a JSON file relative to the repository root. */
export function readJson(relative) {
    const here = GLib.path_get_dirname(GLib.filename_from_uri(import.meta.url)[0]);
    const path = GLib.build_filenamev([here, '..', '..', relative]);
    const [, bytes] = GLib.file_get_contents(path);
    return JSON.parse(new TextDecoder().decode(bytes));
}

export function done() {
    if (failures > 0) {
        printerr(`${failures} test(s) failed`);
        System.exit(1);
    }
}
