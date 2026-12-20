#!/usr/bin/env bash
# Compare the actual UPX downloads on one software-rendered display.
set -euo pipefail
release=$(realpath "${1:?expected a release directory}")
previous=$(realpath "${2:?expected a verified baseline directory}")
version=$(<"$previous/VERSION")
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
for edition in system bundled; do
    files=("$release"/dwarfs-studio-"$edition"-*-linux-x86_64.bin)
    [[ ${#files[@]} == 1 && -s ${files[0]} ]]
    install -m755 "${files[0]}" "$work/$edition-candidate"
    install -m755 "$previous/dwarfs-studio-$edition-$version-linux-x86_64.bin" "$work/$edition-baseline"
done
unset WAYLAND_DISPLAY
export XDG_RUNTIME_DIR="$work"
for driver in /usr/share/vulkan/icd.d/lvp_icd{,.x86_64}.json; do
    if [[ -f $driver ]]; then
        export VK_DRIVER_FILES="$driver"
        break
    fi
done
: "${VK_DRIVER_FILES:?Mesa lavapipe required}"
timeout 360 xvfb-run -a -s '-screen 0 1280x900x24' python3 "$(dirname "$0")/performance.py" "$work" "v$version"
