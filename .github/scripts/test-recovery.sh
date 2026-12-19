#!/usr/bin/env bash
# Keep disk exhaustion confined to a disposable GitHub runner's private tmpfs.
set -euo pipefail
[[ ${RUNNER_ENVIRONMENT:-} == github-hosted && ${GITHUB_ACTIONS:-} == true && $# -gt 0 ]]
scratch=$(mktemp -d)
cleanup() {
    if mountpoint -q "$scratch"; then
        sudo umount "$scratch"
    fi
    rmdir "$scratch"
}
trap cleanup EXIT
sudo mount -t tmpfs -o "size=8M,nodev,nosuid,noexec,mode=0700,uid=$(id -u),gid=$(id -g)" tmpfs "$scratch"
export DWARFS_RECOVERY_TMPFS="$scratch"
"$@"
# A missing test or stripped environment must not quietly disable coverage.
test -f "$scratch/recovered"
echo "Verified recovery after ENOSPC on the isolated 8 MiB tmpfs"
