# SPDX-License-Identifier: GPL-3.0-or-later
# Helpers for the Phase 2 acceptance run (spec §16). Source it:
#   . tests/monitor/fixtures.sh
# ubk_invoke and ubk_state come from the Phase 1 helpers.
. "$(dirname "${BASH_SOURCE[0]}")/../audio/pw-fixtures.sh"

# ubk_burn N SECONDS → N busy processes for SECONDS (one per core to load).
# Waits only for its own processes, so it also works next to other jobs.
ubk_burn() {
    local i pids=()
    for ((i = 0; i < $1; i++)); do
        timeout "$2" yes >/dev/null &
        pids+=($!)
    done
    wait "${pids[@]}"
}

# ubk_signals FEATURE SECONDS → FeatureStateChanged signals of FEATURE seen in SECONDS.
ubk_signals() {
    timeout "$2" dbus-monitor --session \
        "type='signal',interface='io.github.furkan.Ubikit1',member='FeatureStateChanged'" 2>/dev/null \
        | grep -A1 'member=FeatureStateChanged' | grep -c "string \"$1\""
}

# ubk_cpu → ubikitd's average CPU % over 30 s (pidstat from sysstat).
ubk_cpu() {
    LC_ALL=C pidstat -p "$(pgrep -x ubikitd)" 30 1 | awk '/Average/ {print $8}'
}
