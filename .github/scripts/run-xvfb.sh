#!/usr/bin/env bash
# Keep the server alive between the readiness probe and successive X clients.
set -euo pipefail
size=${1:?expected WIDTHxHEIGHT and a command}
[[ $size =~ ^[0-9]+x[0-9]+$ ]]
shift
log=$(mktemp)
trap 'rm -- "$log"' EXIT
xvfb-run -a -e "$log" -s "-screen 0 ${size}x24 -noreset" bash -eu -c '
    for ((attempt=0;attempt<50;attempt++)); do
        if timeout 1 xdotool getdisplaygeometry >/dev/null 2>&1; then
            exec "$@"
        fi
        sleep 0.1
    done
    echo "Xvfb did not accept connections on $DISPLAY" >&2
    exit 1
' xvfb "$@" || {
    status=$?
    echo "Xvfb session failed (status $status)" >&2
    tail -30 "$log" >&2
    exit "$status"
}
