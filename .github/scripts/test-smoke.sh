#!/usr/bin/env bash
# Require both standalone downloads to load an image outside the checkout.
set -euo pipefail
release=$(realpath "${1:?expected a release directory}")
runner=$(realpath "$(dirname "$0")/run-xvfb.sh")
stage=$(mktemp -d)
trap 'rm -r -- "$stage"' EXIT
cd "$stage"
mkdir input
printf 'Studio smoke test\n' >input/example.txt
/usr/bin/mkdwarfs -i input -o "$stage/example.dwarfs" -l 0 --no-history
unset WAYLAND_DISPLAY UPX
export HOME="$stage" XDG_RUNTIME_DIR="$stage"
if [[ -z ${VK_DRIVER_FILES:-} ]]; then
    for driver in /usr/share/vulkan/icd.d/lvp_icd{,.x86_64}.json; do
        if [[ -f $driver ]]; then
            export VK_DRIVER_FILES="$driver"
            break
        fi
    done
fi
: "${VK_DRIVER_FILES:?Install Mesa lavapipe or set VK_DRIVER_FILES to its ICD manifest}"
for edition in system bundled; do
    echo "Opening test image with $edition"
    files=("$release"/dwarfs-studio-"$edition"-*-linux-x86_64.bin)
    [[ ${#files[@]} == 1 && -s ${files[0]} ]]
    install -m755 "${files[0]}" "$stage/$edition"
    timeout -k 5 60 "$runner" 1280x1024 bash -euc '
        export XDG_CONFIG_HOME="$HOME/config-$1"
        config="$XDG_CONFIG_HOME/dwarfs-studio"
        mkdir -p "$config"
        printf "%s\n" "{\"remember\":true}" > "$config/library.json"
        "$HOME/$1" "$2" &
        pid=$!
        trap "kill $pid 2>/dev/null || true; wait $pid || true" EXIT
        for ((attempt=0;attempt<100;attempt++)); do
            kill -0 "$pid" 2>/dev/null || break
            if xdotool search --onlyvisible --all --pid "$pid" &&
                jq -e --arg image "$2" ".recent[0] == \$image" "$config/library.json" >/dev/null; then
                kill -0 "$pid"
                exit 0
            fi
            sleep 0.2
        done
        echo "Studio ($1) failed to open the smoke-test image in a visible window" >&2
        exit 1
    ' smoke "$edition" "$stage/example.dwarfs"
done
