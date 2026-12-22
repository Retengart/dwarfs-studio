#!/usr/bin/env bash
# Verify eligibility without network calls or installing artifacts.
set -euo pipefail
export PR_NUMBER=7 GITHUB_RUN_ID=99 GITHUB_REPOSITORY=example/studio
work=$(mktemp -d)
GITHUB_OUTPUT="$work/output"
export GITHUB_OUTPUT
trap 'rm -r -- "$work"' EXIT
gh() {
    case "$2" in
        */artifacts\?*) echo 42 ;;
        */runs/42) printf '{"event":"pull_request","path":".github/workflows/ci.yml","head_repository":{"full_name":"example/studio"},"pull_requests":[{"number":%s}]}' "$previous_pr" ;;
        */runs/42/jobs\?*)
            jq -n --arg name "$job" --arg status "$conclusion" '{
                jobs: (([$name, "build (system)", "build (bundled)", "build (source)"] |
                    map({name: ., conclusion:"success"})) + [{name:"package",conclusion:$status}])
            }' ;;
        *) return 1 ;;
    esac
}
export -f gh
export previous_pr job conclusion
check() {
    previous_pr=$1 job=$2 conclusion=$3
    : >"$GITHUB_OUTPUT"
    .github/scripts/reusable-build.sh >/dev/null
    [[ $(sed -n 's/^run=//p' "$GITHUB_OUTPUT") == "$4" ]]
}
check 7 test success 42
check 8 test success ''
check 7 pretest success ''
check 7 test failure ''

# Changes to the image loader used for training must invalidate both PGO builds.
export GIT_INDEX_FILE="$work/index"
git read-tree HEAD
check 7 test success 42
before=$(grep '^name=' "$GITHUB_OUTPUT")
blob=$(printf 'new instructions' | git hash-object -w --stdin)
git update-index --cacheinfo "100644,$blob,docs/usage.md"
check 7 test success 42
[[ $(grep '^name=' "$GITHUB_OUTPUT") == "$before" ]] ||
    { echo 'Guide-only edits invalidated compiled code' >&2; exit 1; }
git update-index --chmod=+x docs/usage.md
check 7 test success 42
[[ $(grep '^name=' "$GITHUB_OUTPUT") != "$before" ]] ||
    { echo 'Guide mode changes reused an old package' >&2; exit 1; }
git read-tree HEAD
git update-index --force-remove .github/scripts/performance.py
check 7 test success 42
[[ $(grep '^name=' "$GITHUB_OUTPUT") != "$before" ]] ||
    { echo 'PGO training changes reused an old package' >&2; exit 1; }
