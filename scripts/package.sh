#!/usr/bin/env bash
# Package the committed tree, never arbitrary files from the working directory.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -sm) == 'Linux x86_64' ]] || { echo 'Packaging requires Linux x86_64' >&2; exit 1; }
meta=$(cargo metadata --locked --format-version 1 --no-deps)
version=$(jq -er '.packages[0].version' <<<"$meta")
target=$(jq -er '.target_directory' <<<"$meta")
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
bin="$root-linux-x86_64"
git archive --format=tar --prefix="$root/" "$commit" | tar -xf - -C "$stage"
src="$stage/$root"
app=io.github.Retengart.DwarfsStudio
install -Dm755 "$target/release/dwarfs-studio" "$stage/$bin/bin/dwarfs-studio"
install -Dm644 "$src/assets/$app.desktop" "$stage/$bin/share/applications/$app.desktop"
install -Dm644 "$src/assets/dwarfs.svg" "$stage/$bin/share/icons/hicolor/scalable/apps/$app.svg"
doc="$stage/$bin/share/doc/dwarfs-studio"
install -Dm644 "$src"/{README,SECURITY,CONTRIBUTING,THIRD_PARTY_NOTICES}.md "$src/LICENSE" -t "$doc"
cp -R "$src/docs" "$doc/"
# cargo-about resolves Cargo metadata for all targets, even on a Linux-only build.
cargo fetch --locked
# The raw metadata includes absolute paths. Only ship package names, versions and license texts.
cargo about generate --locked --offline --format json |
    jq -er '
      if (.licenses | length) == 0 then error("missing license data") else
        .licenses[] | .name, (.used_by | map(.crate | .name + " " + .version) | sort | join(", ")), "", .text, ""
      end' > "$doc/DEPENDENCY_LICENSES.txt"
archive() {
    tar --sort=name --mtime="@${SOURCE_DATE_EPOCH:-0}" --owner=0 --group=0 --numeric-owner \
        --mode='u+rwX,go+rX,go-w' -cf - -C "$stage" "$1" | gzip -n >"$stage/$2.tar.gz"
}
if LC_ALL=C grep -aFq -- "$HOME/" "$stage/$bin/bin/dwarfs-studio" "$doc/DEPENDENCY_LICENSES.txt"; then
    echo 'Found a local home path in the release. Check Cargo and rustup path remapping.' >&2
    exit 1
fi
archive "$bin" "$bin"
archive "$root" "$root-source"
(cd "$stage" && sha256sum "$bin.tar.gz" "$root-source.tar.gz" > SHA256SUMS)
out="dist/release/$version"
mkdir -p "$out"
install -m644 "$stage/$bin.tar.gz" "$stage/$root-source.tar.gz" "$stage/SHA256SUMS" "$out/"
(cd "$out" && sha256sum --check SHA256SUMS)
