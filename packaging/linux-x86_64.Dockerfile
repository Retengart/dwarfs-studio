FROM ubuntu:22.04@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    build-essential ca-certificates cmake git pkg-config libxkbcommon-dev libwayland-dev \
    libvulkan-dev libfontconfig1-dev libx11-dev libxi-dev libxkbcommon-x11-dev \
    libxcb1-dev libdbus-1-dev perl python3 && rm -rf /var/lib/apt/lists/*
ENV PATH="/rust/bin:${PATH}" HOME=/build CARGO_HOME=/cargo CARGO_TARGET_DIR=/target
WORKDIR /src
