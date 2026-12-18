#!/usr/bin/env bash
# Inspect the actual linker output. UPX hides its version requirements.
set -euo pipefail
export LC_ALL=C
elf=${1:?expected a raw ELF}
header=$(readelf -Whl "$elf")
[[ $header == *ELF64* && $header == *"Advanced Micro Devices X86-64"* &&
   $header == *"Requesting program interpreter: /lib64/ld-linux-x86-64.so.2]"* ]] ||
    { echo "Unexpected ELF architecture or interpreter: $elf" >&2; exit 1; }
readelf -Wd "$elf" | awk '
/RPATH|RUNPATH/ {print "Unexpected search path", $0; bad=1}
/NEEDED/ {
    print $NF
    if ($NF == "[libc.so.6]") libc=1
    if ($NF !~ /^\[(libc\.so\.6|libm\.so\.6|libgcc_s\.so\.1|libxkbcommon(-x11)?\.so\.0|libxcb\.so\.1|ld-linux-x86-64\.so\.2|lib(pthread|dl|rt)\.so\.[02])\]$/) bad=1
}
END {exit bad || !libc}'
# Reject even weak imports above the baseline. Check version needs as well as
# symbols, since the loader can require versions before resolving imports.
readelf -WV --dyn-syms "$elf" | awk '
/ UND .*@GLIBC_/ || /Name: GLIBC_/ {
    version=$0
    sub(/^.*GLIBC_/, "", version)
    sub(/ .*/, "", version)
    split(version, v, /[.]/)
    if (version !~ /^2\.[0-9]+(\.[0-9]+)?$/ || v[2]+0 > 35 || (v[2]+0 == 35 && v[3]+0 > 0)) {
        print "Incompatible with glibc 2.35:", $0
        bad=1
    }
    if (/ UND /) symbols++
    if (/Name: /) needs++
    if (v[2]+0 > highest) highest=v[2]+0
}
END {
    if (!symbols || !needs) print "Missing glibc imports or version needs"
    else print "Highest GLIBC minor version: 2." highest
    exit bad || !symbols || !needs
}'
sha256sum "$elf"
