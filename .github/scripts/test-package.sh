#!/usr/bin/env bash
# Verify what users download, including a real X11 launch from outside the checkout.
set -euo pipefail
cd "$(dirname "$0")/../.."
meta=$(cargo metadata --locked --format-version 1 --no-deps)
version=$(jq -er '.packages[0].version' <<<"$meta")
target=$(jq -er '.target_directory' <<<"$meta")
stage=$(mktemp -d)
trap 'rm -r -- "$stage"' EXIT
cd "dist/release/$version"
sha256sum --check SHA256SUMS
root="dwarfs-studio-$version"
shipped=("$root-source.tar.gz" "$root-linux-x86_64.tar.gz" "$root-linux-x86_64-bundled.tar.gz")
# Every Studio-controlled byte is scanned, including the embedded executable.
betterleaks fs "${shipped[@]}" SHA256SUMS --redact --no-banner --jobs 3
for file in "${shipped[@]}" "$root-dwarfs-sources.tar.gz"; do
    tar -xzf "$file" -C "$stage"
done
cd "$stage"
# Third-party source trees include test keys. Require exact upstream hashes
# and reject even one extra file, rather than exempting paths in the app.
vendor="$root-dwarfs-sources"
cmp "$root/packaging/dwarfs.lock" "$vendor/dwarfs.lock"
(
    cd "$vendor"
    awk '$2 !~ /^dwarfs-universal-/ { print $1 "  " $2 }' dwarfs.lock | sha256sum --quiet --check -
    # Compare redacted finding locations only after every input hash matches.
    # Default rules still run on the entire vendor tree. Never upload this report.
    report="$stage/vendor.json"
    rc=0
    betterleaks fs . --jobs 3 --silent --redact --output "$report" || rc=$?
    [[ $rc == 0 || $rc == 1 ]]
    jq -e '.scan.state == "complete"' "$report" >/dev/null
    jq '.scan | {betterleaks_version, num_findings, confidence_counts}' "$report"
    fingerprint=$(jq -cr '.findings[] | [.rule_id, (.location.path | split("!")[1:]), .location.start_line, .location.start_column]' "$report" | LC_ALL=C sort | sha256sum)
    if [[ ${fingerprint%% *} != 3b3f42662fc44ae2601cdbef8abbedab38f718b6f635f470c363844dd1d151eb ]]; then
        echo 'Upstream secret scan changed. Review third-party inputs before release.' >&2
        exit 1
    fi
    diff -u <(awk '$2 !~ /^dwarfs-universal-/ {print $2} END {print "dwarfs.lock"}' dwarfs.lock | sort) \
        <(find . -mindepth 1 -printf '%P\n' | sort)
)
cargo build --manifest-path "$root/Cargo.toml" --target-dir "$target" --release --frozen
unset WAYLAND_DISPLAY UPX
export XDG_RUNTIME_DIR="$stage"
if [[ -z ${VK_DRIVER_FILES:-} ]]; then
    for driver in /usr/share/vulkan/icd.d/lvp_icd{,.x86_64}.json; do
        if [[ -f $driver ]]; then
            export VK_DRIVER_FILES="$driver"
            break
        fi
    done
fi
: "${VK_DRIVER_FILES:?Install Mesa lavapipe or set VK_DRIVER_FILES to its ICD manifest}"
for suffix in '' -bundled; do
    binary="$stage/$root-linux-x86_64$suffix"
    doc="$binary/share/doc/dwarfs-studio"
    cmp "$root/LICENSE" "$doc/LICENSE"
    test -s "$doc/DEPENDENCY_LICENSES.txt"
    test -s "$doc/UPX-LICENSE"
    test -s "$doc/UPX-COPYING"
    test -s "$doc/THIRD_PARTY_NOTICES.md"
    grep -Fq 'Zed Industries' "$doc/GPUI-FAST-LICENSE"
    grep -Fq 'Lucide Icons' "$doc/LICENSE-LUCIDE"
    grep -Fq 'Cole Bemis' "$doc/LICENSE-LUCIDE"
    grep -Fq 'gpui-fast ' "$doc/DEPENDENCY_LICENSES.txt"
    if [[ $suffix == -bundled ]]; then
        test -s "$doc/GPL-3.0.txt"
        test -s "$doc/DWARFS-LICENSE"
        "$root/scripts/dwarfs-notices.sh" "$vendor" | cmp - "$doc/DWARFS-DEPENDENCY-LICENSES.txt"
        grep -Fq "GNU LESSER GENERAL PUBLIC LICENSE" "$doc/DWARFS-DEPENDENCY-LICENSES.txt"
        grep -Fq "Tim Kientzle" "$doc/DWARFS-DEPENDENCY-LICENSES.txt"
        grep -Fq "$vendor.tar.gz" "$doc/SOURCE_CODE.txt"
    else
        test ! -e "$doc/DWARFS-LICENSE"
    fi
    cmp "$root/assets/io.github.Retengart.DwarfsStudio.xml" "$binary/share/mime/packages/io.github.Retengart.DwarfsStudio.xml"
    desktop-file-validate "$binary/share/applications/io.github.Retengart.DwarfsStudio.desktop"
    upx -t "$binary/bin/dwarfs-studio"
    xvfb-run -a bash -euc '
    "$1" &
    pid=$!
    trap "kill $pid 2>/dev/null || true; wait $pid || true" EXIT
    for ((attempt=0;attempt<100;attempt++)); do
        kill -0 "$pid"
        if xdotool search --onlyvisible --all --pid "$pid"; then
            sleep 0.5
            kill -0 "$pid"
            exit 0
        fi
        sleep 0.2
    done
    echo "No visible DwarFS Studio window" >&2
    exit 1
' smoke "$binary/bin/dwarfs-studio"
done
