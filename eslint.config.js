// SPDX-License-Identifier: GPL-3.0-or-later
import js from '@eslint/js';

const gjsGlobals = {
    console: 'readonly',
    globalThis: 'readonly',
    log: 'readonly',
    logError: 'readonly',
    print: 'readonly',
    printerr: 'readonly',
};

export default [
    js.configs.recommended,
    {
        files: ['extension/**/*.js', 'tests/extension/**/*.js'],
        languageOptions: {ecmaVersion: 2022, sourceType: 'module', globals: gjsGlobals},
        rules: {'no-unused-vars': ['error', {argsIgnorePattern: '^_', varsIgnorePattern: '^_'}]},
    },
];
