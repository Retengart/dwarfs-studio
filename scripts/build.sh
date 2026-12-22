#!/usr/bin/env bash
# Cargo owns the raw executable. Only publish a verified compressed copy.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -sm) == 'Linux x86_64' ]] || { echo 'Release builds require Linux x86_64' >&2; exit 1; }
target=$(cargo metadata --locked --format-version 1 --no-deps | jq -er .target_directory)
mkdir -p "$target" dist/bin
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
flags=()
name=dwarfs-studio
if (( $# > 1 )); then
    [[ $# == 2 && $2 == --pgo && $1 != test-bundled && ${STUDIO_PORTABLE:-} == 1 ]] ||
        { echo 'Expected a portable system or bundled build with --pgo' >&2; exit 2; }
    # Cargo releases its lock between builds. Keep the shared executable
    # paired with its edition through training, recompilation and installation.
    exec {pgo_lock}>"$target/.studio-pgo.lock"
    flock "$pgo_lock"
fi
case ${1:-system} in
    system) ;;
    bundled|test-bundled)
        scripts/dwarfs.sh tool "$work"
        export DWARFS_UNIVERSAL="$work/dwarfs-universal"
        flags=(--features bundled)
        name+=-bundled
        if [[ $1 == test-bundled ]]; then
            "${STUDIO_CARGO:-cargo}" clippy --release --locked --all-targets --no-deps "${flags[@]}" -- -D warnings
            "${STUDIO_CARGO:-cargo}" nextest run --release --locked "${flags[@]}"
            exit 0
        fi
        ;;
    *) echo 'Expected system, bundled or test-bundled' >&2; exit 2 ;;
esac
if [[ ${STUDIO_PORTABLE:-} == 1 ]]; then
    scripts/portable-build.sh "${@:2}" "${flags[@]}"
    target+=/jammy-x86_64
    if [[ ${2:-} == --pgo ]]; then
        target+=/x86_64-unknown-linux-gnu
    fi
else
    cargo build --locked --release "${flags[@]}"
fi
# Keep the verified input and compressed copy outside disposable Cargo caches.
raw="$work/studio.raw"
cp "$target/release/dwarfs-studio" "$raw"
if [[ ${STUDIO_PORTABLE:-} == 1 ]]; then
    scripts/check-abi.sh "$raw"
fi
if LC_ALL=C grep -aFq -- "$HOME/" "$raw"; then
    echo 'Found a local home path in the executable. Check RUSTFLAGS.' >&2
    exit 1
fi
unset UPX
upx -9 --no-lzma -o "$work/$name" "$raw"
upx -t "$work/$name"
install -m755 "$work/$name" "dist/bin/$name"
