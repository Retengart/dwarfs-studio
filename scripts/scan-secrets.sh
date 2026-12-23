#!/usr/bin/env bash
# Use one explicit offline policy even when CI changes the working directory.
set -euo pipefail
root=$(realpath "$(dirname "$0")/..")
config="$root/.betterleaks.toml"
unset BETTERLEAKS_VALIDATE BETTERLEAKS_ANALYZE BETTERLEAKS_IGNORE_FILE
unset BETTERLEAKS_CONFIG BETTERLEAKS_CONFIG_TOML
flags=(--config "$config" --redact --no-allow-signatures --no-banner --no-color --jobs 3)
case ${1:-} in
    check)
        betterleaks config check "$config" ;;
    history)
        cd "$root"
        [[ $(git rev-parse --is-shallow-repository) == false ]] ||
            { echo 'A full checkout is required to scan history' >&2; exit 1; }
        exec betterleaks git . "${flags[@]}" --revision HEAD --include merges,commit-messages,tag-messages ;;
    fs)
        shift
        (( $# > 0 )) || exit 2
        # Betterleaks 2.0.3 emits no fragment for an empty file. Exercise
        # the same path-only rule without changing the file or its contents.
        for path in "$@"; do
            if [[ -f $path && ! -s $path ]]; then
                printf '%s\0' "$path"
            elif [[ -d $path ]]; then
                if [[ $path != /* ]]; then path="./$path"; fi
                find "$path" -type f -empty -print0
            fi
        done | while IFS= read -r -d '' path; do
            printf '.\n' | betterleaks stdin "${flags[@]}" --isolate-rule=studio-private-file \
                --set-attr "path=$path"
        done
        exec betterleaks fs "${flags[@]}" -- "$@" ;;
    *) echo 'Expected check, history or fs PATH...' >&2; exit 2 ;;
esac
