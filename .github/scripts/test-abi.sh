#!/usr/bin/env bash
# Build synthetic imports so the host glibc version cannot change the boundary.
set -euo pipefail
check=$(realpath scripts/check-abi.sh)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
cd "$tmp"
reject() {
    if "$check" "$1" >log 2>&1; then
        echo "ABI guard accepted $1" >&2
        exit 1
    fi
}
touch empty
reject empty
echo 'void probe(void) {}' >lib.c
echo 'extern void probe(void); void _start(void) { probe(); }' >main.c
for minor in 9 35 36 44; do
    echo "GLIBC_2.$minor { global: probe; };" >versions
    cc -nostdlib -shared lib.c -Wl,--version-script=versions,-soname,libc.so.6 -o stub.so
    cc -nostdlib main.c ./stub.so -o test
    if (( minor <= 35 )); then
        "$check" test
    else
        reject test
        grep -Fq "probe@GLIBC_2.$minor" log
    fi
done
cc -nostdlib main.c ./stub.so -Wl,-rpath,/tmp -o unsafe
reject unsafe
grep -Fq 'Unexpected search path' log
