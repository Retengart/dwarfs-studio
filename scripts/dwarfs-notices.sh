#!/usr/bin/env bash
# Read only the release inputs verified by dwarfs.sh. Keep this list in sync with dwarfs.lock.
set -euo pipefail
export LC_ALL=C
cd "${1:?expected verified DwarFS sources directory}"

notice() {
    local archive=$1 path
    shift
    for path in "$@"; do
        printf '\n===== %s/%s =====\n\n' "${archive%.tar.*}" "$path"
        tar -xOf "$archive" "${archive%.tar.*}/$path"
        printf '\n'
    done
}

notice dwarfs-*.tar.xz folly-memcpy/LICENSE frozen/LICENSE fsst/LICENSE ricepp/LICENSE
notice boost-*.tar.xz LICENSE_1_0.txt
notice brotli-*.tar.gz LICENSE
notice flac-*.tar.xz COPYING.Xiph
notice fmt-*.tar.gz LICENSE
notice fuse-*.tar.gz LICENSE LGPL2.txt
notice jemalloc-*.tar.bz2 COPYING
notice libarchive-*.tar.xz COPYING
# COPYING refers to individual copyright holders and the UC Regents terms.
tar -xOf libarchive-*.tar.xz --wildcards '*/libarchive/*.[ch]' |
    grep -aiE '^[[:space:]*]*copyright \(c\)' | sort -u
tar -xOf libarchive-*.tar.xz --wildcards '*/libarchive/archive_write_add_filter_compress.c' |
    sed '/^#include/,$d'
notice libressl-*.tar.gz COPYING
notice lz4-*.tar.gz lib/LICENSE
notice musl-*.tar.gz COPYRIGHT
notice parallel-hashmap-*.tar.gz LICENSE
notice range-v3-*.tar.gz LICENSE.txt
notice utfcpp-*.tar.gz LICENSE
notice xxHash-*.tar.gz LICENSE
notice xz-*.tar.xz COPYING.0BSD
notice zstd-*.tar.gz LICENSE

printf '\n===== DwarFS Universal (MIT portions) and JSON for Modern C++ =====\n\n'
printf 'Copyright (c) Marcus Holland-Moritz\n'
grep '^// SPDX-FileCopyrightText:' json.hpp | sort -u
tar -xOf dwarfs-*.tar.xz --wildcards '*/LICENSES/MIT.txt' | sed '/^Copyright (c) <year>/d'
