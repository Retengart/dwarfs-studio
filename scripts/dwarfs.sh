#!/usr/bin/env bash
# Materialize only pinned upstream bytes. Never execute the downloaded build scripts.
set -euo pipefail
cd "$(dirname "$0")/.."
mode=${1:?expected tool or sources}
dest=${2:?expected destination directory}
case "$mode" in tool|sources) ;; *) exit 2 ;; esac
cache=$(cargo metadata --locked --format-version 1 --no-deps | jq -er .target_directory)/bundle-cache
mkdir -p "$cache" "$dest"
work=$(mktemp -d "$cache/.fetch.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
while read -r hash file url; do
    [[ $file =~ ^[A-Za-z0-9][A-Za-z0-9._+-]*$ && $hash =~ ^[0-9a-f]{64}$ && $url == https://* ]]
    if [[ $file == dwarfs-universal-* ]]; then
        [[ $mode == tool ]] || continue
    else
        [[ $mode == sources ]] || continue
    fi
    if [[ ! -f $cache/$file ]]; then
        curl --fail --silent --show-error --location --retry 3 --proto '=https' \
            --connect-timeout 20 --max-time 300 "$url" -o "$work/$file"
        (cd "$work" && echo "$hash  $file" | sha256sum --check --quiet)
        mv "$work/$file" "$cache/$file"
    fi
    cp "$cache/$file" "$dest/$file"
    (cd "$dest" && echo "$hash  $file" | sha256sum --check --quiet)
    if [[ $mode == tool ]]; then
        chmod 500 "$dest/$file"
        "$dest/$file" --extract-wrapped-binary "$dest/dwarfs-universal"
        exit 0
    fi
done < packaging/dwarfs.lock
[[ $mode == sources ]]
