#!/usr/bin/env bash
# Verify eligibility without network calls or installing artifacts.
set -euo pipefail
export PR_NUMBER=7 GITHUB_RUN_ID=99 GITHUB_REPOSITORY=example/studio
GITHUB_OUTPUT=$(mktemp)
export GITHUB_OUTPUT
trap 'rm -- "$GITHUB_OUTPUT"' EXIT
gh() {
    case "$2" in
        */artifacts\?*) echo 42 ;;
        */runs/42) printf '{"event":"pull_request","path":".github/workflows/ci.yml","head_repository":{"full_name":"example/studio"},"pull_requests":[{"number":%s}]}' "$previous_pr" ;;
        */runs/42/jobs\?*) printf '{"jobs":[{"name":"%s","conclusion":"success"},{"name":"package","conclusion":"%s"}]}' "$job" "$conclusion" ;;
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
