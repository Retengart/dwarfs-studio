#!/usr/bin/env bash
# Compare the actual UPX downloads on one software-rendered display.
set -euo pipefail
release=$(realpath "${1:?expected a release directory}")
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
for edition in system bundled; do
    files=("$release"/dwarfs-studio-"$edition"-*-linux-x86_64.bin)
    [[ ${#files[@]} == 1 && -s ${files[0]} ]]
    install -m755 "${files[0]}" "$work/$edition-candidate"
    curl --fail --silent --show-error --location --retry 3 --proto '=https' --max-time 120 \
        "https://github.com/Retengart/dwarfs-studio/releases/download/v0.1.0/dwarfs-studio-$edition-0.1.0-linux-x86_64.bin" \
        -o "$work/$edition-baseline"
done
(
    cd "$work"
    sha256sum --check <<'HASHES'
994b836c5737f70ca31b2191fba338f6251ab971800cca3be749acde43e5be9c  system-baseline
322b2cb4bf720bedd41ddfc581a759deddca3cc76cea0c35820b973cc95d84b6  bundled-baseline
HASHES
    chmod 755 ./*-baseline
)
unset WAYLAND_DISPLAY
export XDG_RUNTIME_DIR="$work"
for driver in /usr/share/vulkan/icd.d/lvp_icd{,.x86_64}.json; do
    if [[ -f $driver ]]; then
        export VK_DRIVER_FILES="$driver"
        break
    fi
done
: "${VK_DRIVER_FILES:?Mesa lavapipe required}"
timeout 360 xvfb-run -a -s '-screen 0 1280x900x24' python3 "$(dirname "$0")/performance.py" "$work"
