// SPDX-License-Identifier: GPL-3.0-or-later
// Writing to the clipboard with Ubikit's own sources (spec §6.3).

// --- G1 result (Task 1, spec §4.1 / §26); do not edit after the gate ---
// GJS 1.80 cannot register a Meta.SelectionSource subclass with async read
// vfuncs ("VFunc read_async accepts another callback as a parameter"), so
// every source carries one MIME type (the F column of §4.1).
export const MULTI_MIME = false;
// Owning an empty source and unset_owner()-ing it leaves the selection
// without an owner (criterion 6); set_owner(type, null) does not.
export const CLEAR_BY_UNSET = true;
// The file list format Nautilus pasted from a single-MIME source
// (criterion 7); with both accepted, x-special/gnome-copied-files.
export const FILES_MIMES = ['x-special/gnome-copied-files'];
// --- end of G1 result ---
