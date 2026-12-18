FROM ubuntu:22.04@sha256:076e7bf82319619f28dd0aa9c02ab34b055ad37100395b4f49a2ffba04fb5e11
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    build-essential ca-certificates cmake git pkg-config libxkbcommon-dev libwayland-dev \
    libvulkan-dev libfontconfig1-dev libx11-dev libxi-dev libxkbcommon-x11-dev \
    libxcb1-dev libdbus-1-dev perl python3 && rm -rf /var/lib/apt/lists/*
ENV PATH="/rust/bin:${PATH}" HOME=/build CARGO_HOME=/cargo CARGO_TARGET_DIR=/target
WORKDIR /src
