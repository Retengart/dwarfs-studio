#!/usr/bin/env bash
# Require Studio to map a native Wayland window without an X11 fallback.
set -euo pipefail
release=$(realpath "$1")
for edition in system bundled; do
    echo "Testing $edition on headless Weston"
    (
        work=$(mktemp -d)
        export HOME="$work" XDG_RUNTIME_DIR="$work" WAYLAND_DISPLAY=wayland-studio
        unset XDG_CONFIG_HOME
        # shellcheck disable=SC2329 # Invoked by the EXIT trap.
        cleanup() {
            if [[ -n ${client:-} ]]; then
                kill "$client" 2>/dev/null || true
                wait "$client" || true
            fi
            kill "$server" 2>/dev/null || true
            wait "$server" || true
            rm -r -- "$work"
        }
        # The headless backend has no wl_seat. Only Weston sees the virtual X server.
        WAYLAND_DEBUG=server weston --backend=x11-backend.so --socket="$WAYLAND_DISPLAY" \
            --idle-time=0 --no-config --width=1280 --height=900 >"$work/weston.log" 2>&1 &
        server=$!
        unset DISPLAY
        trap cleanup EXIT
        for ((i=0;i<100;i++)); do
            [[ ! -S $work/$WAYLAND_DISPLAY ]] || break
            kill -0 "$server" 2>/dev/null || break
            sleep 0.1
        done
        if [[ ! -S $work/$WAYLAND_DISPLAY ]]; then
            tail -40 "$work/weston.log" >&2
            exit 1
        fi
        files=("$release"/dwarfs-studio-"$edition"-*-linux-x86_64.bin)
        [[ ${#files[@]} == 1 && -x ${files[0]} ]]
        "${files[0]}" &
        client=$!
        for ((i=0;i<150;i++)); do
            kill -0 "$client" 2>/dev/null || break
            if awk '
                /xdg_toplevel.*set_app_id\("io\.github\.Retengart\.DwarfsStudio"\)/ { studio=1 }
                studio && /wl_surface.*\.attach\(wl_buffer/ { buffer=1 }
                buffer && /wl_surface.*\.commit\(/ { shown=1 }
                END { exit !shown }
            ' "$work/weston.log"; then
                kill -0 "$server" "$client"
                exit 0
            fi
            sleep 0.2
        done
        echo 'No Studio window buffer committed on Wayland' >&2
        tail -40 "$work/weston.log" >&2
        exit 1
    )
done
