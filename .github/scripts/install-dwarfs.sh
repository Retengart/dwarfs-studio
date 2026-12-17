#!/usr/bin/env bash
# For disposable GitHub-hosted Linux runners. Do not replace existing host tools.
set -euo pipefail
dir=$(mktemp -d)
trap 'rm -r -- "$dir"' EXIT
cd "$dir"
name=dwarfs-0.15.10-Linux-x86_64
curl --fail --silent --show-error --location --retry 3 --proto '=https' \
    "https://github.com/mhx/dwarfs/releases/download/v0.15.10/$name.tar.xz" -o tools.tar.xz
echo 'cf90c6fca3b0a069bf5f0a2b66ca613ed78f53f0a9d1bc4a73c08330492cd4b3  tools.tar.xz' | sha256sum --check
tar -xJf tools.tar.xz "$name/bin"
for exe in dwarfs dwarfsck dwarfsextract mkdwarfs pxattr; do
    if [[ -e "/usr/bin/$exe" ]]; then
        cmp "$name/bin/$exe" "/usr/bin/$exe"
    else
        [[ ${RUNNER_ENVIRONMENT:-} == github-hosted && ${GITHUB_ACTIONS:-} == true ]]
        sudo install -m755 "$name/bin/$exe" "/usr/bin/$exe"
    fi
done
