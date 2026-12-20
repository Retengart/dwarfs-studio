#!/usr/bin/env bash
# Run only Cargo and its build scripts in Jammy, with no network or credentials.
set -euo pipefail
target=${CARGO_TARGET_DIR:?}/jammy-x86_64
mkdir -p "$target"
args=()
if [[ -n ${DWARFS_UNIVERSAL:-} ]]; then
    args+=(-v "$DWARFS_UNIVERSAL:/engine:ro" -e DWARFS_UNIVERSAL=/engine)
fi
sysroot=$(rustc --print sysroot)
build() {
    docker run --rm --network none --user "$(id -u):$(id -g)" \
        -v "$sysroot:/rust:ro" \
        -v "${CARGO_HOME:-$HOME/.cargo}/registry:/cargo/registry:ro" \
        -v "$PWD:/src:ro" -v "$target:/target" "${args[@]}" \
        -e "RUSTFLAGS=--remap-path-prefix=/src=/build${1:+ $1}" dwarfs-studio:jammy \
        cargo build --frozen --release "${@:2}"
}
if [[ ${1:-} != --pgo ]]; then
    build '' "$@"
    exit 0
fi
shift
# Keep the host build scripts out of the profile. Train the raw executable
# outside the offline builder, with a fresh profile for each edition and run.
triple=x86_64-unknown-linux-gnu
profdata="$sysroot/lib/rustlib/$triple/bin/llvm-profdata"
[[ -x $profdata ]] || { echo 'Install llvm-tools-preview for this Rust toolchain' >&2; exit 1; }
profile=$(mktemp -d "$target/pgo.XXXXXXXX")
trap 'rm -r -- "$profile"' EXIT
build -Cprofile-generate=/tmp --target "$triple" "$@"
LLVM_PROFILE_FILE="$profile/%m.profraw" XDG_RUNTIME_DIR="$profile" \
    timeout 120 xvfb-run -a -s '-screen 0 1280x900x24' \
    /usr/bin/python3 -B .github/scripts/pgo.py train "$target/$triple/release/dwarfs-studio"
"$profdata" merge -o "$profile/merged.profdata" "$profile"/*.profraw
"$profdata" show "$profile/merged.profdata"
build "-Cprofile-use=/target/${profile##*/}/merged.profdata" --target "$triple" "$@"
