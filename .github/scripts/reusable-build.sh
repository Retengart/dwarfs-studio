#!/usr/bin/env bash
# A package from another run is eligible only inside this same-repository PR.
set -euo pipefail
[[ $PR_NUMBER =~ ^[0-9]+$ ]]
digest=$(git ls-files --stage -z -- . \
    ':!.github/scripts/test-install.sh' ':!.github/scripts/test-wayland.sh' \
    ':!.github/scripts/studio-window.awk' ':!.github/scripts/test-performance.sh' \
    ':!.github/scripts/performance.py' | sha256sum)
name="linux-tests-pr-$PR_NUMBER-${digest%% *}"
echo "name=$name" >>"$GITHUB_OUTPUT"
api="repos/$GITHUB_REPOSITORY/actions"
# API outages and expired artifacts fall back to a normal build.
if ! runs=$(gh api "$api/artifacts?name=$name&per_page=10" \
    --jq '.artifacts[] | select(.expired==false) | .workflow_run.id'); then
    exit 0
fi
for run in $runs; do
    [[ $run =~ ^[0-9]+$ && $run != "$GITHUB_RUN_ID" ]] || continue
    info=$(gh api "$api/runs/$run") || continue
    jq -e --arg repo "$GITHUB_REPOSITORY" --argjson pr "$PR_NUMBER" '
        .path == ".github/workflows/ci.yml" and .event == "pull_request" and
        .head_repository.full_name == $repo and any(.pull_requests[]; .number == $pr)
    ' <<<"$info" >/dev/null || continue
    jobs=$(gh api "$api/runs/$run/jobs?per_page=100") || continue
    jq -e '[.jobs[] | select(.conclusion=="success") | .name] |
        index("test") != null and index("package") != null' <<<"$jobs" >/dev/null || continue
    echo "Reusing verified test binaries from run $run"
    echo "run=$run" >>"$GITHUB_OUTPUT"
    exit 0
done
