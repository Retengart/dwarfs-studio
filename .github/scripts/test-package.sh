#!/usr/bin/env bash
# Verify what users download, including a real X11 launch from outside the checkout.
set -euo pipefail
cd "$(dirname "$0")/../.."
meta=$(cargo metadata --locked --format-version 1 --no-deps)
version=$(jq -er '.packages[0].version' <<<"$meta")
target=$(jq -er '.target_directory' <<<"$meta")
stage=$(mktemp -d)
trap 'rm -r -- "$stage"' EXIT
commit=$(git rev-parse --verify HEAD)
upx_path=$(realpath -e "$(mise which upx)")
upx_dir=${upx_path%/*}
scripts/dwarfs.sh tool "$stage/tools"
cd "dist/release/$commit"
grep -Fxq "# commit $commit" SHA256SUMS
sha256sum --check SHA256SUMS
release=$PWD
root="dwarfs-studio-$version"
shipped=("$root-source.tar.gz" "$root-linux-x86_64.tar.gz" "$root-linux-x86_64-bundled.tar.gz")
# Every Studio-controlled byte is scanned, including the embedded executable.
betterleaks fs "${shipped[@]}" ./*.{bin,AppImage,deb,rpm,pkg.tar.zst} SHA256SUMS --redact --no-banner --jobs 3
for file in "${shipped[@]}" "$root-dwarfs-sources.tar.gz"; do
    tar -xmzf "$file" -C "$stage"
done
cd "$stage"
[[ $(cat "$root/REVISION") == "$commit" ]]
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
(
    cd "$root"
    export CARGO_TARGET_DIR="$target"
    scripts/portable-build.sh
    DWARFS_UNIVERSAL="$stage/tools/dwarfs-universal" scripts/portable-build.sh --features bundled
)
mkdir input
printf 'Studio smoke test\n' >input/example.txt
/usr/bin/mkdwarfs -i input -o "$stage/example.dwarfs" -l 0 --no-history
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
    grep -Fxq "## DwarFS Studio $version" "$doc/docs/release-notes.md"
    cmp "$root/docs/appimage-notices.md" "$doc/docs/appimage-notices.md"
    grep -Fq 'Microsoft Corporation, Daan Leijen' "$doc/docs/appimage-notices.md"
    cmp "$root/LICENSE" "$doc/LICENSE"
    cmp "$root/REVISION" "$doc/REVISION"
    test -s "$doc/DEPENDENCY_LICENSES.txt"
    cmp "$upx_dir/LICENSE" "$doc/UPX-LICENSE"
    cmp "$upx_dir/COPYING" "$doc/UPX-COPYING"
    cmp "$root/THIRD_PARTY_NOTICES.md" "$doc/THIRD_PARTY_NOTICES.md"
    grep -Fq 'Zed Industries' "$doc/GPUI-FAST-LICENSE"
    grep -Fq 'Lucide Icons' "$doc/LICENSE-LUCIDE"
    grep -Fq 'Cole Bemis' "$doc/LICENSE-LUCIDE"
    grep -Fq 'gpui-fast ' "$doc/DEPENDENCY_LICENSES.txt"
    if [[ $suffix == -bundled ]]; then
        cmp "$vendor/dwarfs.lock" "$doc/dwarfs.lock"
        tar -xJOf "$vendor"/dwarfs-*.tar.xz --wildcards --no-wildcards-match-slash '*/LICENSE' |
            cmp - "$doc/DWARFS-LICENSE"
        tar -xJOf "$vendor"/dwarfs-*.tar.xz --wildcards '*/LICENSES/GPL-3.0-or-later.txt' |
            cmp - "$doc/GPL-3.0.txt"
        "$root/scripts/dwarfs-notices.sh" "$vendor" | cmp - "$doc/DWARFS-DEPENDENCY-LICENSES.txt"
        grep -Fq "GNU LESSER GENERAL PUBLIC LICENSE" "$doc/DWARFS-DEPENDENCY-LICENSES.txt"
        grep -Fq "Tim Kientzle" "$doc/DWARFS-DEPENDENCY-LICENSES.txt"
        grep -Fxq "https://github.com/Retengart/dwarfs-studio/releases/download/v$version/$vendor.tar.gz" "$doc/SOURCE_CODE.txt"
    else
        test ! -e "$doc/DWARFS-LICENSE"
    fi
    cmp "$root/assets/io.github.Retengart.DwarfsStudio.xml" "$binary/share/mime/packages/io.github.Retengart.DwarfsStudio.xml"
    desktop-file-validate "$binary/share/applications/io.github.Retengart.DwarfsStudio.desktop"
    upx -t "$binary/bin/dwarfs-studio"
    edition=system
    if [[ -n $suffix ]]; then edition=bundled; fi
    cmp "$binary/bin/dwarfs-studio" "$release/dwarfs-studio-$edition-$version-linux-x86_64.bin"
    # Check the final image separately so a missing runtime notice cannot pass
    # simply because it was absent in both the AppDir and the packaged image.
    mkdir "$stage/appimage-$edition"
    (cd "$stage/appimage-$edition" && "$release/dwarfs-studio-$edition-$version-linux-x86_64.AppImage" --appimage-extract >/dev/null)
    image_doc="$stage/appimage-$edition/squashfs-root/usr/share/doc/dwarfs-studio"
    cmp "$root/packaging/appimage-runtime.LICENSE" "$image_doc/appimage-runtime.LICENSE"
    diff -qr --exclude=appimage-runtime.LICENSE "$doc" "$image_doc"
    xvfb-run -a bash -euc '
    export XDG_CONFIG_HOME="$2"
    config="$XDG_CONFIG_HOME/dwarfs-studio"
    mkdir -p "$config"
    printf "%s\n" "{\"remember\":true}" > "$config/library.json"
    "$1" "$3" &
    pid=$!
    trap "kill $pid 2>/dev/null || true; wait $pid || true" EXIT
    for ((attempt=0;attempt<100;attempt++)); do
        kill -0 "$pid"
        if xdotool search --onlyvisible --all --pid "$pid" &&
            jq -e --arg image "$3" ".recent[0] == \$image" "$config/library.json" >/dev/null; then
            kill -0 "$pid"
            exit 0
        fi
        sleep 0.2
    done
    echo "Studio failed to open the smoke-test image in a visible window" >&2
    exit 1
' smoke "$binary/bin/dwarfs-studio" "$stage/config$suffix" "$stage/example.dwarfs"
done
