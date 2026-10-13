#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Helpers for the Phase 1 acceptance run (spec §14). Usage:
#   source tests/audio/pw-fixtures.sh
# They only touch nodes named ubikit-test-* and streams started here, and
# ubk_cleanup puts the default output and input back.

UBK_RUN="${XDG_RUNTIME_DIR:-/tmp}"
UBK_SILENCE="$UBK_RUN/ubikit-silence.wav"
UBK_PIDS="$UBK_RUN/ubikit-fixture-pids"
UBK_DEFAULTS="$UBK_RUN/ubikit-fixture-defaults"

# PipeWire global id of the first node whose PROP equals VALUE.
ubk_node() {
    pw-dump | jq -r --arg p "$1" --arg v "$2" \
        '[.[] | select(.type == "PipeWire:Interface:Node" and .info.props[$p] == $v) | .id][0] // empty'
}

_ubk_wait_node() {
    local i
    for i in $(seq 50); do
        [[ -n "$(ubk_node node.name "$1")" ]] && return 0
        sleep 0.1
    done
    echo "node $1 did not appear" >&2
    return 1
}

# ubk_sink NAME DESC [EXTRA_PROPS]
ubk_sink() {
    pw-cli create-node adapter "{ factory.name=support.null-audio-sink node.name=$1 node.description=\"$2\" media.class=Audio/Sink object.linger=true audio.position=[FL FR] ${3:-} }" >/dev/null
    _ubk_wait_node "$1"
}

# ubk_source NAME DESC
# media.class is Audio/Source, not Audio/Source/Virtual: wpctl set-default
# refuses the latter ("is not a device node").
ubk_source() {
    pw-cli create-node adapter "{ factory.name=support.null-audio-sink node.name=$1 node.description=\"$2\" media.class=Audio/Source object.linger=true audio.position=[FL FR] }" >/dev/null
    _ubk_wait_node "$1"
}

ubk_destroy() {
    local id
    id="$(ubk_node node.name "$1")"
    [[ -n "$id" ]] && pw-cli destroy "$id" >/dev/null
}

_ubk_silence() {
    [[ -f "$UBK_SILENCE" ]] && return 0
    python3 - "$UBK_SILENCE" <<'PY'
import sys, wave
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(48000)
    w.writeframes(b"\0" * 48000 * 4 * 120)
PY
}

# ubk_play APP_ID APP_NAME [TARGET [ROLE]] — 120 s of silence in the background; prints the PID.
# The stream gets its own media.role (default: ubikit-test-APP_ID): WirePlumber
# remembers the volume of the last stream per role ("Music" is pw-play's
# default) and would hand that to every real stream of the same role, and to
# the next test stream. Pass another ROLE to start a stream WirePlumber knows
# nothing about, so only Ubikit can give it a saved gain.
ubk_play() {
    _ubk_silence
    local target=() role="${4:-ubikit-test-$1}"
    [[ -n "${3:-}" ]] && target=(--target "$3")
    pw-play -P "{ application.id = \"$1\" application.name = \"$2\" media.role = \"$role\" }" "${target[@]}" "$UBK_SILENCE" >/dev/null 2>&1 &
    echo $! >>"$UBK_PIDS"
    echo $!
}

_ubk_unwrap() {
    python3 -c 'import ast, sys; print(ast.literal_eval(sys.stdin.read().strip())[0])'
}

# ubk_sink_of APP_ID → node.name of the sink the app's stream is linked to
# (pw-link shows every pw-play as "pw-play"; this tells the streams apart).
ubk_sink_of() {
    pw-dump | jq -r --arg v "$1" '
        (map(select(.type == "PipeWire:Interface:Node")) | map({key: (.id | tostring), value: .info.props}) | from_entries) as $n
        | [.[] | select(.type == "PipeWire:Interface:Link")
            | select($n[(.info["output-node-id"] | tostring)]["application.id"] == $v)
            | $n[(.info["input-node-id"] | tostring)]["node.name"]] | unique | .[]'
}

# ubk_invoke FEATURE ACTION JSON → the result JSON (the error text on stderr and status 1 on failure)
ubk_invoke() {
    local out
    out="$(gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit \
        --method io.github.furkan.Ubikit1.Invoke "$1" "$2" "${3:-{\}}")" || return 1
    _ubk_unwrap <<<"$out"
}

# ubk_state FEATURE → the state JSON
ubk_state() {
    local out
    out="$(gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit \
        --method io.github.furkan.Ubikit1.GetState "$1")" || return 1
    _ubk_unwrap <<<"$out"
}

_ubk_default_id() {
    wpctl inspect "$1" 2>/dev/null | sed -n '1s/^id \([0-9]*\),.*/\1/p'
}

# The value of a key of the "default" metadata, compact JSON; empty when unset.
_ubk_default_meta() {
    pw-dump | jq -c --arg k "$1" '[.[] | select(.type == "PipeWire:Interface:Metadata"
        and .props["metadata.name"] == "default") | .metadata[]? | select(.key == $k) | .value][0] // empty'
}

# Saves the default sink/source ids and the *configured* default keys, so
# ubk_cleanup can put back exactly what was there (including "no key at all").
ubk_save_defaults() {
    {
        printf 'ids %s %s\n' "$(_ubk_default_id @DEFAULT_AUDIO_SINK@)" "$(_ubk_default_id @DEFAULT_AUDIO_SOURCE@)"
        printf 'sink %s\n' "$(_ubk_default_meta default.configured.audio.sink)"
        printf 'source %s\n' "$(_ubk_default_meta default.configured.audio.source)"
    } >"$UBK_DEFAULTS"
}

_ubk_restore_key() {
    if [[ -n "$2" ]]; then
        pw-metadata -n default 0 "$1" "$2" Spa:String:JSON >/dev/null
    else
        pw-metadata -n default 0 "$1" -d >/dev/null
    fi
}

ubk_cleanup() {
    if [[ -f "$UBK_PIDS" ]]; then
        xargs -r kill 2>/dev/null <"$UBK_PIDS"
        rm -f "$UBK_PIDS"
    fi
    pw-dump | jq -r '.[] | select(.type == "PipeWire:Interface:Node"
        and ((.info.props["node.name"] // "") | startswith("ubikit-test-"))) | .id' |
        xargs -r -n1 pw-cli destroy >/dev/null
    if [[ -f "$UBK_DEFAULTS" ]]; then
        local _ sink_id source_id sink source
        read -r _ sink_id source_id <<<"$(grep '^ids ' "$UBK_DEFAULTS")"
        sink="$(grep '^sink ' "$UBK_DEFAULTS" | cut -d' ' -f2-)"
        source="$(grep '^source ' "$UBK_DEFAULTS" | cut -d' ' -f2-)"
        _ubk_restore_key default.configured.audio.sink "$sink"
        _ubk_restore_key default.configured.audio.source "$source"
        sleep 0.5
        # The effective default follows the configured one; nudge it only if it did not.
        if [[ -n "$sink_id" && "$(_ubk_default_id @DEFAULT_AUDIO_SINK@)" != "$sink_id" ]]; then
            wpctl set-default "$sink_id"
            _ubk_restore_key default.configured.audio.sink "$sink"
        fi
        if [[ -n "$source_id" && "$(_ubk_default_id @DEFAULT_AUDIO_SOURCE@)" != "$source_id" ]]; then
            wpctl set-default "$source_id"
            _ubk_restore_key default.configured.audio.source "$source"
        fi
        rm -f "$UBK_DEFAULTS"
    fi
}
