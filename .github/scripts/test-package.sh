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
tar -xzf "$root-source.tar.gz" -C "$stage"
tar -xzf "$root-linux-x86_64.tar.gz" -C "$stage"
cd "$stage"
binary="$stage/$root-linux-x86_64"
cmp "$root/LICENSE" "$binary/share/doc/dwarfs-studio/LICENSE"
test -s "$binary/share/doc/dwarfs-studio/DEPENDENCY_LICENSES.txt"
desktop-file-validate "$binary/share/applications/io.github.Retengart.DwarfsStudio.desktop"
cargo build --manifest-path "$root/Cargo.toml" --target-dir "$target" --release --frozen
unset WAYLAND_DISPLAY
export XDG_RUNTIME_DIR="$stage" LIBGL_ALWAYS_SOFTWARE=1 WGPU_BACKEND=gl
xvfb-run -a bash -euc '
    "$1" &
    pid=$!
    trap "kill $pid 2>/dev/null || true; wait $pid || true" EXIT
    timeout 45 xdotool search --sync --onlyvisible --all --pid "$pid" --class "^dwarfs-studio$"
    kill -0 "$pid"
' smoke "$binary/bin/dwarfs-studio"
