// SPDX-License-Identifier: GPL-3.0-or-later
// Keeps the service's consumer leases alive (spec §6.5): `watch` when a
// surface starts showing a feature, renewal every 5 s (20 s for the top
// bar) while it does, `unwatch` when it stops. Needs come from
// lease-model.js.
import GLib from 'gi://GLib';

const RENEW_SECONDS = {panel: 5, detail: 5, topbar: 20};

function same(a, b) {
    return JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
}

export class LeaseManager {
    constructor(client) {
        this._client = client;
        this._wanted = {panel: {}, detail: {}, topbar: {}};
        this._timers = {panel: 0, detail: 0, topbar: 0};
    }

    _call(feature, action, args) {
        // Quiet: a feature that just stopped must not raise an error banner.
        this._client?.invoke(feature, action, args, {quiet: true});
    }

    /** `needs` maps feature → needs for one client (`panel`, `detail`, `topbar`). */
    set(client, needs) {
        const old = this._wanted[client];
        this._wanted[client] = needs;
        for (const feature of Object.keys(old)) {
            if (!(feature in needs))
                this._call(feature, 'unwatch', {client});
        }
        for (const [feature, list] of Object.entries(needs)) {
            if (!same(old[feature], list))
                this._call(feature, 'watch', {client, needs: list});
        }
        const active = Object.keys(needs).length > 0;
        if (active && !this._timers[client]) {
            this._timers[client] = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, RENEW_SECONDS[client], () => {
                for (const [feature, list] of Object.entries(this._wanted[client]))
                    this._call(feature, 'watch', {client, needs: list});
                return GLib.SOURCE_CONTINUE;
            });
        } else if (!active && this._timers[client]) {
            GLib.source_remove(this._timers[client]);
            this._timers[client] = 0;
        }
    }

    /** After the service restarted: every lease again. */
    resend() {
        for (const [client, needs] of Object.entries(this._wanted)) {
            for (const [feature, list] of Object.entries(needs))
                this._call(feature, 'watch', {client, needs: list});
        }
    }

    destroy() {
        for (const client of Object.keys(this._wanted))
            this.set(client, {});
        this._client = null;
    }
}
