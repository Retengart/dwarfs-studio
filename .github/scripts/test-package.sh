#!/usr/bin/env bash
# Verify what users download, including the contents of both AppImages.
set -euo pipefail
cd "$(dirname "$0")/../.."
scanner="$PWD/scripts/scan-secrets.sh"
meta=$(cargo metadata --locked --format-version 1 --no-deps)
version=$(jq -er '.packages[0].version' <<<"$meta")
stage=$(mktemp -d)
trap 'rm -r -- "$stage"' EXIT
commit=$(git rev-parse --verify HEAD)
upx_path=$(realpath -e "$(mise which upx)")
upx_dir=${upx_path%/*}
cd "dist/release/$commit"
grep -Fxq "# commit $commit" SHA256SUMS
sha256sum --check SHA256SUMS
release=$PWD
root="dwarfs-studio-$version"
shipped=("$root-source.tar.gz" "$root-linux-x86_64.tar.gz" "$root-linux-x86_64-bundled.tar.gz")
# Every Studio-controlled byte is scanned, including the embedded executable.
"$scanner" fs "${shipped[@]}" ./*.{bin,AppImage,deb,rpm,pkg.tar.zst} SHA256SUMS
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
    unset BETTERLEAKS_VALIDATE BETTERLEAKS_ANALYZE BETTERLEAKS_IGNORE_FILE
    unset BETTERLEAKS_CONFIG BETTERLEAKS_CONFIG_TOML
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
unset UPX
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
    for menu in folder image compare; do
        file=dwarfs-studio-$menu.desktop
        test -x "$binary/share/kio/servicemenus/$file"
        cmp "$root/assets/$file" "$binary/share/kio/servicemenus/$file"
    done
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
done
