#!/bin/sh
# Starts Tube Foundry. On PipeWire systems the app talks to PipeWire through its JACK interface (pw-jack),
# so it shows up and can be patched like any other JACK app.
dir=$(dirname "$(readlink -f "$0")")
bin="${TUBE_FOUNDRY_BIN:-$dir/../lib/tube-foundry/tube-foundry}"
if [ -z "${JACK_DEFAULT_SERVER:-}" ] && command -v pw-jack >/dev/null 2>&1; then
    exec pw-jack "$bin" "$@"
fi
exec "$bin" "$@"
