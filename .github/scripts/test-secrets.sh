#!/usr/bin/env bash
# Rule fixtures alone cannot verify how the filesystem scanner handles empty files.
set -euo pipefail
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
mkdir "$work/input"
touch "$work/input/id_ed25519.pub"
scripts/scan-secrets.sh fs "$work/input"

reject() {
    local rc=0
    scripts/scan-secrets.sh fs "$1" >"$work/result" 2>&1 || rc=$?
    if [[ $rc != 1 ]] || ! grep -Fq studio-private-file "$work/result"; then
        echo 'Expected a private filename finding' >&2
        exit 1
    fi
}
touch "$work/input/.env"
reject "$work/input/.env"
reject "$work/input"
printf 'debug=false\n' >"$work/input/.env.custom.local"
reject "$work/input/.env.custom.local"
