#!/usr/bin/env bash
# Package the committed tree and the two mandatory UPX builds.
set -euo pipefail
export LC_ALL=C
unset UPX
cd "$(dirname "$0")/.."
version=$(cargo metadata --locked --format-version 1 --no-deps | jq -er '.packages[0].version')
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
git archive --format=tar --prefix="$root/" "$commit" | tar -xf - -C "$stage"
src="$stage/$root"
app=io.github.Retengart.DwarfsStudio
doc="$stage/common/share/doc/dwarfs-studio"
install -Dm644 "$src/assets/$app.desktop" "$stage/common/share/applications/$app.desktop"
install -Dm644 "$src/assets/dwarfs.svg" "$stage/common/share/icons/hicolor/scalable/apps/$app.svg"
install -Dm644 "$src"/{README,SECURITY,CONTRIBUTING,THIRD_PARTY_NOTICES}.md "$src/LICENSE" -t "$doc"
cp -R "$src/docs" "$doc/"
upx_dir=$(dirname "$(mise which upx)")
install -m644 "$upx_dir/LICENSE" "$doc/UPX-LICENSE"
install -m644 "$upx_dir/COPYING" "$doc/UPX-COPYING"

# cargo-about resolves Cargo metadata for all targets, even on a Linux-only build.
cargo fetch --locked
cargo about generate --locked --offline --format json |
    jq -er '
      if (.licenses | length) == 0 then error("missing license data") else
        .licenses[] | .name, (.used_by | map(.crate | .name + " " + .version) | sort | join(", ")), "", .text, ""
      end' > "$doc/DEPENDENCY_LICENSES.txt"
if grep -aFq -- "$HOME/" "$doc/DEPENDENCY_LICENSES.txt"; then
    echo 'Found a local home path in license notices' >&2
    exit 1
fi

archive() {
    tar --sort=name --mtime="@${SOURCE_DATE_EPOCH:-0}" --owner=0 --group=0 --numeric-owner \
        --mode='u+rwX,go+rX,go-w' -cf - -C "$stage" "$1" | gzip -n -1 >"$stage/$2.tar.gz"
}
vendor="$root-dwarfs-sources"
scripts/dwarfs.sh sources "$stage/$vendor"
cp "$src/packaging/dwarfs.lock" "$stage/$vendor/"
archive "$vendor" "$vendor"
archive "$root" "$root-source"
for suffix in '' -bundled; do
    bin="$root-linux-x86_64$suffix"
    cp -R "$stage/common" "$stage/$bin"
    install -Dm755 "dist/bin/dwarfs-studio$suffix" "$stage/$bin/bin/dwarfs-studio"
    upx -t "$stage/$bin/bin/dwarfs-studio"
    if [[ $suffix == -bundled ]]; then
        notices="$stage/$bin/share/doc/dwarfs-studio"
        tar -xJOf "$stage/$vendor"/dwarfs-*.tar.xz --wildcards '*/LICENSE' >"$notices/DWARFS-LICENSE"
        tar -xJOf "$stage/$vendor"/dwarfs-*.tar.xz --wildcards '*/LICENSES/GPL-3.0-or-later.txt' >"$notices/GPL-3.0.txt"
        cp "$src/packaging/dwarfs.lock" "$notices/"
        printf 'DwarFS Universal source and build scripts: %s.tar.gz\nhttps://github.com/Retengart/dwarfs-studio/releases/download/v%s/%s.tar.gz\n' \
            "$vendor" "$version" "$vendor" >"$notices/SOURCE_CODE.txt"
    fi
    archive "$bin" "$bin"
done
out="dist/release/$version"
mkdir -p "$out"
(cd "$stage" && sha256sum -- *.tar.gz > SHA256SUMS)
install -m644 "$stage"/*.tar.gz "$stage/SHA256SUMS" "$out/"
(cd "$out" && sha256sum --check SHA256SUMS)
