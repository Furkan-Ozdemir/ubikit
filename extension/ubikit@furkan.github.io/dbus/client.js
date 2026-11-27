// SPDX-License-Identifier: GPL-3.0-or-later
// Talks to ubikitd. Starting the proxy (or calling a method) D-Bus-activates
// the service.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

import {shouldReport} from '../panel/model.js';

const BUS_NAME = 'io.github.furkan.Ubikit1';
const OBJECT_PATH = '/io/github/furkan/Ubikit';
export const API_VERSION = 1;

const IFACE = `<node>
  <interface name="io.github.furkan.Ubikit1">
    <method name="GetCatalog"><arg type="s" direction="out"/></method>
    <method name="Invoke">
      <arg type="s" direction="in"/>
      <arg type="s" direction="in"/>
      <arg type="s" direction="in"/>
      <arg type="s" direction="out"/>
    </method>
    <method name="GetState"><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
    <method name="OpenSettings"><arg type="s" direction="in"/></method>
    <method name="Quit"/>
    <signal name="FeatureStateChanged"><arg type="s"/><arg type="s"/></signal>
    <signal name="CatalogChanged"/>
    <property name="ApiVersion" type="u" access="read"/>
  </interface>
</node>`;

const UbikitProxy = Gio.DBusProxy.makeProxyWrapper(IFACE);

// "Quit Ubikit" from the top bar icon (spec §28): until "Start Ubikit", or
// until something else starts the service, no call may D-Bus-activate it.
// Module-level, so it outlives the extension's disable/enable (screen lock,
// a language change); a new login starts without it.
let stoppedByUser = false;

/** For tests: forget a Quit of an earlier test. */
export function resetStoppedByUser() {
    stoppedByUser = false;
}

const SHELL_PORTS = {
    // The wrapper builds the proxy asynchronously when given a callback.
    createProxy: (callback, cancellable) =>
        new UbikitProxy(Gio.DBus.session, BUS_NAME, OBJECT_PATH, callback, cancellable),
    // Watching a name never starts its owner.
    watchName: onChange => Gio.bus_watch_name(Gio.BusType.SESSION, BUS_NAME, Gio.BusNameWatcherFlags.NONE,
        () => onChange(true), () => onChange(false)),
    unwatchName: id => Gio.bus_unwatch_name(id),
};

// "GDBus.Error:io.github.furkan.Ubikit1.Error.Failed: text" → "text"
function messageOf(error) {
    if (error instanceof GLib.Error && Gio.DBusError.is_remote_error(error))
        Gio.DBusError.strip_remote_error(error);
    return error.message;
}

export class UbikitClient {
    /**
     * @param {object} callbacks {onCatalog, onState, onHealth, onError}
     * @param {object} [ports] the bus calls (tests pass fakes)
     */
    constructor({onCatalog, onState, onHealth, onError}, ports = SHELL_PORTS) {
        this._callbacks = {onCatalog, onState, onHealth, onError};
        this._ports = ports;
        this._watchId = 0;
        this._sawVanish = false;
        this._pendingSettings = null;
        this._destroyed = false;
        this._proxy = null;
        this._creating = false;
        this._warnedCreate = false;
        this._lastError = null;
        this._lastFailedRefresh = 0;
        this._signalIds = [];
        this._ownerId = 0;
        this._states = new Map();
        this._statesListeners = new Map();
        this._nextListener = 1;
        this._cancellable = new Gio.Cancellable();
        if (stoppedByUser)
            this._enterStopped();
        else
            this._createProxy();
    }

    /** Whether the user quit Ubikit from the top bar icon (spec §28). */
    get stopped() {
        return stoppedByUser;
    }

    /**
     * "Quit Ubikit": the service saves, stops and stays stopped; no call of
     * this or a later client starts it again until startService().
     */
    async quitService() {
        if (this._destroyed || stoppedByUser)
            return;
        const proxy = this._proxy;
        stoppedByUser = true;
        this._enterStopped();
        if (!proxy)
            return;
        try {
            await proxy.QuitAsync();
        } catch (e) {
            // Given up (the scratchpad keeps unsaved notes, an older service
            // without Quit): it runs on, so this client, or the next one after
            // a disable during the wait, talks to it again.
            this._leaveStopped();
            if (this._destroyed)
                return;
            this._report(messageOf(e));
            this.refresh();
        }
    }

    /** "Start Ubikit": D-Bus-activates the service again (through systemd). */
    startService() {
        if (this._destroyed)
            return;
        this._leaveStopped();
        if (this._proxy)
            this.refresh();
        else
            this._createProxy();
    }

    _enterStopped() {
        this._setHealth(true, false);
        if (!this._watchId) {
            this._sawVanish = false;
            this._watchId = this._ports.watchName(owned => this._onOwnerWhileStopped(owned));
        }
    }

    _leaveStopped() {
        stoppedByUser = false;
        if (this._watchId) {
            this._ports.unwatchName(this._watchId);
            this._watchId = 0;
        }
    }

    // Right after Quit the old service still owns the name: only an owner
    // after it left means someone (the settings app, a login) started it.
    _onOwnerWhileStopped(owned) {
        if (this._destroyed || !stoppedByUser)
            return;
        if (!owned)
            this._sawVanish = true;
        else if (this._sawVanish)
            this.startService();
    }

    // Starting the proxy D-Bus-activates the service. A failed start is
    // retried by the next refresh().
    _createProxy() {
        if (this._creating || this._destroyed || this._proxy)
            return;
        this._creating = true;
        try {
            this._ports.createProxy((proxy, error) => this._onProxy(proxy, error), this._cancellable);
        } catch (e) {
            this._onProxy(null, e);
        }
    }

    _onProxy(proxy, error) {
        if (this._destroyed)
            return;
        this._creating = false;
        if (error) {
            if (!this._warnedCreate) {
                this._warnedCreate = true;
                console.warn(`Ubikit: cannot reach the service: ${error.message}`);
            }
            this._setHealth(true, false);
            return;
        }
        this._warnedCreate = false;
        this._proxy = proxy;
        this._signalIds.push(proxy.connectSignal('CatalogChanged', () => this.refresh()));
        this._signalIds.push(proxy.connectSignal('FeatureStateChanged', (_proxy, _sender, [feature, state]) => {
            let parsed;
            try {
                parsed = JSON.parse(state);
            } catch (e) {
                console.warn(`Ubikit: bad state for ${feature}: ${e.message}`);
                return;
            }
            // After Quit the leaving service's last states: only the stopped
            // ones matter (cleaning mode's `quit` marker, §28).
            if (stoppedByUser && parsed?.status !== 'stopped')
                return;
            this._callbacks.onState(feature, parsed);
            this._states.set(feature, parsed);
            this._publishStates();
        }));
        if (this._pendingSettings !== null) {
            const page = this._pendingSettings;
            this._pendingSettings = null;
            this.openSettings(page);
        }
        this._ownerId = proxy.connect('notify::g-name-owner', () => {
            if (proxy.g_name_owner && stoppedByUser)
                return;
            if (proxy.g_name_owner)
                this.refresh();
            else
                this._setHealth(true, false);
        });
        this.refresh();
    }

    _setHealth(serviceDown, versionMismatch) {
        if (this._destroyed)
            return;
        if (serviceDown || versionMismatch) {
            this._states = new Map();
            this._publishStates();
        }
        this._callbacks.onHealth({loading: false, serviceDown, versionMismatch, stopped: stoppedByUser});
    }

    _versionMismatch() {
        const version = this._proxy?.ApiVersion;
        return version !== null && version !== undefined && version !== API_VERSION;
    }

    async refresh() {
        // After Quit a call would D-Bus-activate the service again.
        if (this._destroyed || stoppedByUser)
            return;
        const proxy = this._proxy;
        if (!proxy) {
            this._createProxy();
            return;
        }
        // A known, different version means no further calls at all.
        if (this._versionMismatch()) {
            this._setHealth(false, true);
            return;
        }
        try {
            const [json] = await proxy.GetCatalogAsync();
            if (this._destroyed)
                return;
            // The property cache fills once the service is up.
            if (this._versionMismatch()) {
                this._setHealth(false, true);
                return;
            }
            const catalog = JSON.parse(json);
            this._setHealth(false, false);
            this._callbacks.onCatalog(catalog);
            this._states = new Map(catalog.features.map(f => [f.id, f.state]));
            this._publishStates();
        } catch (e) {
            if (!this._destroyed) {
                console.warn(`Ubikit: ${e.message}`);
                this._setHealth(true, false);
            }
        }
    }

    _report(message) {
        const now = GLib.get_monotonic_time() / 1000;
        if (!shouldReport(this._lastError, message, now))
            return;
        this._lastError = {text: message, time: now};
        this._callbacks.onError(message);
    }

    // A burst of failing calls (a slider drag) asks for one refresh a second.
    _refreshAfterFailure() {
        const now = GLib.get_monotonic_time() / 1000;
        if (now - this._lastFailedRefresh < 1000)
            return;
        this._lastFailedRefresh = now;
        this.refresh();
    }

    /**
     * Parsed result, or null after reporting the error. `quiet` calls (lease
     * renewals, history fetches) only log: a feature that just stopped must
     * not raise an error banner. `onError(message)`, if given, also gets the
     * service's error text, so a caller can show it in place.
     */
    async invoke(feature, action, args = {}, {quiet = false, onError = null} = {}) {
        if (!this._proxy || stoppedByUser || this._versionMismatch())
            return null;
        let json;
        try {
            [json] = await this._proxy.InvokeAsync(feature, action, JSON.stringify(args));
        } catch (e) {
            if (this._destroyed)
                return null;
            const message = messageOf(e);
            try {
                onError?.(message);
            } catch (err) {
                console.warn(`Ubikit: ${feature}.${action} error handler failed: ${err.message}`);
            }
            if (quiet) {
                console.debug(`Ubikit: ${feature}.${action}: ${message}`);
                return null;
            }
            this._report(message);
            this._refreshAfterFailure();
            return null;
        }
        if (this._destroyed)
            return null;
        try {
            return JSON.parse(json);
        } catch (e) {
            console.warn(`Ubikit: bad reply from ${feature}.${action}: ${e.message}`);
            return null;
        }
    }

    async getState(feature) {
        if (!this._proxy || stoppedByUser || this._versionMismatch())
            return null;
        try {
            const [json] = await this._proxy.GetStateAsync(feature);
            return JSON.parse(json);
        } catch (e) {
            console.warn(`Ubikit: ${e.message}`);
            return null;
        }
    }

    /** fn(Map<feature id, state>) on every catalog load and state change; an empty map while the service is down. */
    addStatesListener(fn) {
        const id = this._nextListener++;
        this._statesListeners.set(id, fn);
        fn(this._states);
        return id;
    }

    removeStatesListener(id) {
        this._statesListeners.delete(id);
    }

    _publishStates() {
        for (const fn of [...this._statesListeners.values()]) {
            try {
                fn(this._states);
            } catch (e) {
                console.warn(`Ubikit: state listener failed: ${e.message}`);
            }
        }
    }

    /** Opens the settings app; after Quit this starts the service again, which the app needs anyway. */
    openSettings(page) {
        if (this._destroyed)
            return;
        if (stoppedByUser)
            this.startService();
        if (!this._proxy) {
            this._pendingSettings = page;
            return;
        }
        this._proxy.OpenSettingsAsync(page).catch(e => {
            if (!this._destroyed)
                this._report(messageOf(e));
        });
    }

    destroy() {
        this._destroyed = true;
        if (this._watchId) {
            this._ports.unwatchName(this._watchId);
            this._watchId = 0;
        }
        this._statesListeners.clear();
        this._cancellable.cancel();
        if (this._proxy) {
            for (const id of this._signalIds)
                this._proxy.disconnectSignal(id);
            if (this._ownerId)
                this._proxy.disconnect(this._ownerId);
        }
        this._signalIds = [];
        this._proxy = null;
    }
}
