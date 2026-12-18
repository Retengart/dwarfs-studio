#!/usr/bin/env bash
# Run only Cargo and its build scripts in Jammy, with no network or credentials.
set -euo pipefail
target=${CARGO_TARGET_DIR:?}/jammy-x86_64
mkdir -p "$target"
args=()
if [[ -n ${DWARFS_UNIVERSAL:-} ]]; then
    args+=(-v "$DWARFS_UNIVERSAL:/engine:ro" -e DWARFS_UNIVERSAL=/engine)
fi
docker run --rm --network none --user "$(id -u):$(id -g)" \
    -v "$(rustc --print sysroot):/rust:ro" \
    -v "${CARGO_HOME:-$HOME/.cargo}/registry:/cargo/registry:ro" \
    -v "$PWD:/src:ro" -v "$target:/target" "${args[@]}" \
    -e RUSTFLAGS='--remap-path-prefix=/src=/build' dwarfs-studio:jammy \
    cargo build --frozen --release "$@"
