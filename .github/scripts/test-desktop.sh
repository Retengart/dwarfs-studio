#!/usr/bin/env bash
# Test the shipped files without an installed Studio, FUSE or host display.
set -euo pipefail
release=$(realpath "$1")
runner=$(realpath "$(dirname "$0")/run-xvfb.sh")
for base in ubuntu:22.04 ubuntu:24.04 debian:bookworm-slim debian:13-slim; do
    echo "Testing $base"
    runtime=$(docker build -q --build-arg BASE="$base" - <<'DOCKER'
ARG BASE
FROM ${BASE}
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    libxkbcommon-x11-0 libwayland-client0 libvulkan1 mesa-vulkan-drivers fonts-dejavu-core \
    libfontconfig1 libx11-6 libxi6 libdbus-1-3 xvfb xauth xdotool && rm -rf /var/lib/apt/lists/*
DOCKER
)
    docker run --rm -i --network none --user 10001:10001 -v "$release:/release:ro" -v "$runner:/run-xvfb.sh:ro" "$runtime" bash -se <<'TEST'
set -eu
getconf GNU_LIBC_VERSION
export HOME XDG_RUNTIME_DIR
HOME=$(mktemp -d)
XDG_RUNTIME_DIR=$HOME
for file in /release/*.bin /release/*.AppImage; do
    echo "$file"
    cp "$file" "$HOME/studio"
    chmod +x "$HOME/studio"
    timeout -k 5 60 bash /run-xvfb.sh 1280x1024 bash -ec '
        APPIMAGE_EXTRACT_AND_RUN=1 "$HOME/studio" &
        pid=$!
        trap "kill $pid 2>/dev/null || true; wait $pid || true" EXIT
        for ((i=0;i<150;i++)); do
            kill -0 "$pid"
            if xdotool search --onlyvisible --name "DwarFS Studio"; then exit 0; fi
            sleep 0.2
        done
        exit 1'
    rm "$HOME/studio"
done
TEST
done
