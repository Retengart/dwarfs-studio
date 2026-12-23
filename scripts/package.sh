#!/usr/bin/env bash
# Package the committed tree and the two mandatory UPX builds.
set -euo pipefail
# Release payloads must be readable by users other than the builder.
umask 022
export LC_ALL=C
unset UPX
cd "$(dirname "$0")/.."
flags=(--pgo)
mode=${1:-}
case "$mode" in
    '') [[ $# == 0 ]] ;;
    --no-pgo)
        [[ $# == 1 && -z ${RELEASE_TAG:-} ]] ||
            { echo 'Only untagged builds accept --no-pgo' >&2; exit 2; }
        flags=() ;;
    --build-edition|--import-edition)
        [[ $# == 2 && ( $2 == system || $2 == bundled ) ]]
        edition=$2 ;;
    --assemble|--rebuild-source) [[ $# == 1 ]] ;;
    *) echo "Unexpected packaging mode: $mode" >&2; exit 2 ;;
esac
if [[ $mode == --import-edition || -n ${PRIOR_COMMIT:-} ]]; then
    [[ ( $mode == --import-edition || $mode == --assemble ) &&
        ${GITHUB_EVENT_NAME:-} == pull_request && -z ${RELEASE_TAG:-} &&
        ${PRIOR_COMMIT:-} =~ ^[0-9a-f]{40}$ ]] ||
        { echo 'Only PR checks can import a previous build' >&2; exit 2; }
fi
repo=$PWD
meta=$(cargo metadata --locked --format-version 1 --no-deps)
version=$(jq -er '.packages[0].version' <<<"$meta")
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[1-9][0-9]*)?$ ]]
CARGO_TARGET_DIR=$(jq -er .target_directory <<<"$meta")
export CARGO_TARGET_DIR
if [[ -n ${RELEASE_TAG:-} && $RELEASE_TAG != "v$version" ]]; then
    echo "Expected v$version from Cargo.toml" >&2
    exit 1
fi
[[ $(git rev-parse --show-toplevel) == "$PWD" ]] || { echo 'Run from a Git checkout' >&2; exit 1; }
commit=$(git rev-parse --verify HEAD)
git diff --quiet "$commit" -- || { echo 'Commit tracked changes before packaging' >&2; exit 1; }
stage=$(mktemp -d)
trap 'rm -r -- "$stage"' EXIT
root="dwarfs-studio-$version"
# Refresh input mtimes so a shared Cargo target cannot reuse generated code from another checkout.
git archive --format=tar --prefix="$root/" "$commit" | tar -xmf - -C "$stage"
src="$stage/$root"
archive() {
    tar --sort=name --mtime="@${SOURCE_DATE_EPOCH:-0}" --owner=0 --group=0 --numeric-owner \
        --mode='u+rwX,go+rX,go-w' -cf - -C "$stage" "$1" | gzip -n -1 >"$stage/$2.tar.gz"
}
# Archive the exact build inputs before Cargo or any build script can write to them.
printf '%s\n' "$commit" >"$src/REVISION"
archive "$root" "$root-source"
source_sum() {
    (cd "$stage" && sha256sum "$root-source.tar.gz")
}
# Regenerate the manifest from fixed paths. Never follow filenames from an artifact.
manifest() {
    printf 'commit %s\nprior %s\nedition %s\n' "$commit" "${PRIOR_COMMIT:-none}" "$1"
    source_sum
    (cd "$src/dist/bin" && sha256sum "$2")
}
cmp "$repo/mise.toml" "$src/mise.toml"
export MISE_TRUSTED_CONFIG_PATHS="$src"
cd "$src"
if [[ $mode != --import-edition ]]; then
    # cargo-about needs dependencies for all platforms even when only assembling.
    cargo fetch --locked
    if [[ $mode != --assemble ]]; then
        docker build -t dwarfs-studio:jammy - <packaging/linux-x86_64.Dockerfile
        export STUDIO_PORTABLE=1
    fi
fi
case "$mode" in
    --rebuild-source)
        # Rebuild the tarball itself. Assembly checks its exact bytes before shipping.
        mkdir "$stage/rebuild"
        tar -xmf "$stage/$root-source.tar.gz" -C "$stage/rebuild"
        cd "$stage/rebuild/$root"
        export MISE_TRUSTED_CONFIG_PATHS="$PWD"
        scripts/dwarfs.sh tool "$stage/tools"
        scripts/portable-build.sh
        DWARFS_UNIVERSAL="$stage/tools/dwarfs-universal" scripts/portable-build.sh --features bundled
        mkdir -p "$repo/dist/rebuild"
        source_sum >"$repo/dist/rebuild/source.sha256"
        exit 0 ;;
    --build-edition|--import-edition)
        name=dwarfs-studio
        if [[ $edition == bundled ]]; then name+=-bundled; fi
        if [[ $mode == --build-edition ]]; then
            scripts/build.sh "$edition" --pgo
        else
            prior="$repo/dist/previous"
            file="dwarfs-studio-$edition-$version-linux-x86_64.bin"
            [[ ! -L $prior && -f $prior/$file && ! -L $prior/$file && -f $prior/SHA256SUMS && ! -L $prior/SHA256SUMS ]]
            grep -Fxq "# commit $PRIOR_COMMIT" "$prior/SHA256SUMS"
            install -Dm755 "$prior/$file" "dist/bin/$name"
            hash=$(sha256sum <"dist/bin/$name")
            grep -Fxq "${hash%% *}  $file" "$prior/SHA256SUMS"
        fi
        out="$repo/dist/pgo/$edition"
        install -Dm755 "dist/bin/$name" "$out/$name"
        manifest "$edition" "$name" >"$out/manifest"
        exit 0 ;;
    --assemble)
        # A same-PR reuse has already rebuilt both editions for identical build inputs.
        if [[ -z ${PRIOR_COMMIT:-} ]]; then
            check="$repo/dist/rebuild/source.sha256"
            [[ ! -L $repo/dist/rebuild && -f $check && ! -L $check ]]
            source_sum | cmp - "$check"
        fi
        for edition in system bundled; do
            name=dwarfs-studio
            if [[ $edition == bundled ]]; then name+=-bundled; fi
            dir="$repo/dist/pgo/$edition"
            [[ ! -L $repo/dist/pgo && ! -L $dir && -f $dir/$name && ! -L $dir/$name &&
                -f $dir/manifest && ! -L $dir/manifest ]]
            install -Dm755 "$dir/$name" "dist/bin/$name"
            manifest "$edition" "$name" | cmp - "$dir/manifest"
        done ;;
    *)
        scripts/build.sh bundled "${flags[@]}"
        scripts/build.sh system "${flags[@]}" ;;
esac
cd "$repo"
# mise may expose a symlink under .mise-bins. The notices sit beside the real executable.
upx_path=$(realpath -e "$(mise which upx)")
upx_dir=${upx_path%/*}
doc="$stage/common/share/doc/dwarfs-studio"
install -Dm644 "$upx_dir/LICENSE" "$doc/UPX-LICENSE"
install -m644 "$upx_dir/COPYING" "$doc/UPX-COPYING"
cd "$src"
app=io.github.Retengart.DwarfsStudio
install -Dm644 "$src/assets/$app.desktop" "$stage/common/share/applications/$app.desktop"
install -Dm755 "$src"/assets/dwarfs-studio-*.desktop -t "$stage/common/share/kio/servicemenus"
install -Dm644 "$src/assets/$app.xml" "$stage/common/share/mime/packages/$app.xml"
install -Dm644 "$src/assets/dwarfs.svg" "$stage/common/share/icons/hicolor/scalable/apps/$app.svg"
install -Dm644 "$src"/{README,SECURITY,CONTRIBUTING,THIRD_PARTY_NOTICES}.md "$src/LICENSE" -t "$doc"
cp -R "$src/docs" "$doc/"
install -m644 "$src/REVISION" "$doc/REVISION"

# Preserve the exact renderer and icon notices from Cargo's locked sources.
metadata=$(cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-unknown-linux-gnu)
crate_dir() {
    jq -er --arg name "$1" '[.packages[] | select(.name == $name) | .manifest_path] |
        if length == 1 then .[0] | rtrimstr("/Cargo.toml") else error("expected one " + $name) end' <<<"$metadata"
}
install -m644 "$(crate_dir gpui-fast)/LICENSE" "$doc/GPUI-FAST-LICENSE"
install -m644 "$(crate_dir gpui-kit-assets)/LICENSE-LUCIDE" "$doc/LICENSE-LUCIDE"
unset metadata
cargo about generate --locked --offline --format json |
    jq -er '
      if (.licenses | length) == 0 then error("missing license data") else
        .licenses[] | .name, (.used_by | map(.crate | .name + " " + .version) | sort | join(", ")), "", .text, ""
      end' > "$doc/DEPENDENCY_LICENSES.txt"
if grep -aFq -- "$HOME/" "$doc/DEPENDENCY_LICENSES.txt"; then
    echo 'Found a local home path in license notices' >&2
    exit 1
fi

vendor="$root-dwarfs-sources"
scripts/dwarfs.sh sources "$stage/$vendor"
cp "$src/packaging/dwarfs.lock" "$stage/$vendor/"
archive "$vendor" "$vendor"
for suffix in '' -bundled; do
    bin="$root-linux-x86_64$suffix"
    cp -R "$stage/common" "$stage/$bin"
    install -Dm755 "dist/bin/dwarfs-studio$suffix" "$stage/$bin/bin/dwarfs-studio"
    upx -t "$stage/$bin/bin/dwarfs-studio"
    if [[ $suffix == -bundled ]]; then
        notices="$stage/$bin/share/doc/dwarfs-studio"
        tar -xJOf "$stage/$vendor"/dwarfs-*.tar.xz --wildcards --no-wildcards-match-slash '*/LICENSE' >"$notices/DWARFS-LICENSE"
        scripts/dwarfs-notices.sh "$stage/$vendor" >"$notices/DWARFS-DEPENDENCY-LICENSES.txt"
        tar -xJOf "$stage/$vendor"/dwarfs-*.tar.xz --wildcards '*/LICENSES/GPL-3.0-or-later.txt' >"$notices/GPL-3.0.txt"
        cp "$src/packaging/dwarfs.lock" "$notices/"
        printf 'DwarFS Universal source and build scripts: %s.tar.gz\nhttps://github.com/Retengart/dwarfs-studio/releases/download/v%s/%s.tar.gz\n' \
            "$vendor" "$version" "$vendor" >"$notices/SOURCE_CODE.txt"
    fi
    archive "$bin" "$bin"
    edition=dwarfs-studio-system
    if [[ -n $suffix ]]; then edition=dwarfs-studio-bundled; fi
    install -m755 "$stage/$bin/bin/dwarfs-studio" "$stage/$edition-$version-linux-x86_64.bin"
    scripts/appimage.sh "$stage/$bin" "$stage" "$edition" "$version"
    scripts/native-packages.sh "$stage/$bin" "$stage" "$edition" "$version"
done
cd "$repo"
[[ $(git rev-parse HEAD) == "$commit" ]] || { echo 'HEAD changed during packaging' >&2; exit 1; }
out="dist/release/$commit"
mkdir -p "$out" dist/bin
(cd "$stage" && { printf '# commit %s\n' "$commit"; sha256sum -- *.tar.gz *.bin *.AppImage *.deb *.rpm *.pkg.tar.zst; } > SHA256SUMS)
install -m644 "$stage"/*.{tar.gz,deb,rpm,pkg.tar.zst} "$stage/SHA256SUMS" "$out/"
install -m755 "$stage"/*.{bin,AppImage} "$out/"
(cd "$out" && sha256sum --check SHA256SUMS)
install -m755 "$src/dist/bin/dwarfs-studio" "$src/dist/bin/dwarfs-studio-bundled" dist/bin/
