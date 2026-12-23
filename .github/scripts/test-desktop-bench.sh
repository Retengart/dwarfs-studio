#!/usr/bin/env bash
# Use copies of the packaged binaries. Never modify the downloads under test.
set -euo pipefail
release=$(realpath "${1:?expected a release directory}")
mode=${2:-quick}
[[ $mode == quick || $mode == full ]]
scripts=$(realpath "$(dirname "$0")")
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
unset WAYLAND_DISPLAY UPX LC_ALL LC_MESSAGES
export XDG_RUNTIME_DIR="$work" HOME="$work" LANG=C.UTF-8
if [[ -z ${VK_DRIVER_FILES:-} ]]; then
    for driver in /usr/share/vulkan/icd.d/lvp_icd{,.x86_64}.json; do
        if [[ -f $driver ]]; then
            export VK_DRIVER_FILES="$driver"
            break
        fi
    done
fi
: "${VK_DRIVER_FILES:?Mesa lavapipe required}"
for edition in system bundled; do
    files=("$release"/dwarfs-studio-"$edition"-*-linux-x86_64.bin)
    [[ ${#files[@]} == 1 && -s ${files[0]} ]]
    install -m755 "${files[0]}" "$work/$edition-candidate"
    upx -t "$work/$edition-candidate"
    upx -d -o "$work/$edition-baseline" "$work/$edition-candidate"
done
timeout -k 10 240 "$scripts/run-xvfb.sh" 1280x900 /usr/bin/python3 -B "$scripts/performance.py" "$work" --upx
for edition in system bundled; do
    report="viewport-$edition.json"
    timeout -k 10 600 "$scripts/run-xvfb.sh" 1280x900 /usr/bin/python3 -B \
        "$scripts/viewport-bench.py" "$mode" "$work/$edition-candidate" >"$work/$report"
    mv "$work/$report" "$report"
    jq -r --arg edition "$edition" '
        "### Scrolling in \($edition) (\(.files) files, \(.samples) events)",
        "Median \(.median_ms) ms, p95 \(.p95_ms) ms. RSS change \(.rss_growth_mib) MiB, PSS change \(.pss_growth_mib) MiB."
    ' "$report" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
done
