#!/usr/bin/env bash
# Native relink check using the release's DwarFS and FUSE sources, never the prebuilt tool.
set -euo pipefail
lock=$(realpath "$(dirname "$0")/../packaging/dwarfs.lock")
vendor=$(realpath "${1:?expected extracted DwarFS sources directory}")
(
    cd "$vendor"
    awk '$2 !~ /^dwarfs-universal-/ {print $1 "  " $2}' "$lock" | sha256sum --quiet --check -
)
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
cd "$work"
prefix="$work/prefix"
for archive in dwarfs-0.15.10.tar.xz fuse-3.18.2.tar.gz parallel-hashmap-2.0.0.tar.gz range-v3-0.12.0.tar.gz utfcpp-4.1.1.tar.gz; do
    tar xf "$vendor/$archive"
done
tar xf "$vendor/boost-1.91.0-1.tar.xz" --exclude='*/test/*' --exclude='*/doc/*' --exclude='*/example/*'
export CMAKE_BUILD_PARALLEL_LEVEL=${CMAKE_BUILD_PARALLEL_LEVEL:-2}
cmake -S boost-1.91.0-1 -B boost-build -G Ninja -DCMAKE_INSTALL_PREFIX="$prefix" \
    -DBOOST_INCLUDE_LIBRARIES='chrono;filesystem;program_options;process' \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_CXX_FLAGS_RELEASE='-O0 -DNDEBUG'
cmake --build boost-build --target install
# DwarFS also consumes Boost headers outside its declared compiled components.
find boost-1.91.0-1/libs -type d -path '*/include/boost' -exec cp -anl '{}' "$prefix/include/" \;
install -Dm644 "$vendor/json.hpp" "$prefix/include/nlohmann/json.hpp"
cp -R utfcpp-4.1.1/source/* "$prefix/include/"
meson setup fuse-build fuse-3.18.2 --prefix="$prefix" --libdir=lib --default-library=static \
    -Dutils=false -Dtests=false -Dexamples=false -Duseroot=false -Denable-io-uring=false
ninja -C fuse-build -j "$CMAKE_BUILD_PARALLEL_LEVEL" install
export PKG_CONFIG_PATH="$prefix/lib/pkgconfig"
cmake -S dwarfs-0.15.10 -B build -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DWITH_UNIVERSAL_BINARY=ON -DONLY_UNIVERSAL_BINARIES=ON -DWITH_MAN_PAGES=OFF \
    -DFETCHCONTENT_FULLY_DISCONNECTED=ON -DCMAKE_PREFIX_PATH="$prefix" \
    -DCMAKE_CXX_FLAGS_RELEASE='-O0 -DNDEBUG' \
    -DFETCHCONTENT_SOURCE_DIR_RANGE-V3="$work/range-v3-0.12.0" \
    -DFETCHCONTENT_SOURCE_DIR_PARALLEL-HASHMAP="$work/parallel-hashmap-2.0.0"
grep -Fq "$prefix/lib/libfuse3.a" build/build.ninja
cmake --build build --target dwarfsuniversal
tool=build/universal/dwarfs-universal
"$tool" --tool=dwarfs --help > help.txt
grep -Fq 'fuse-3.18.2' help.txt
mkdir in out
echo 'Universal relink check' > in/example
"$tool" --tool=mkdwarfs -i in -o test.dwarfs --no-history
"$tool" --tool=dwarfsck -i test.dwarfs --check-integrity --quiet
"$tool" --tool=dwarfsextract -i test.dwarfs -o out
cmp in/example out/example
