#!/usr/bin/env bash
# Resolve once per run so every upgrade and benchmark uses the same signed release.
set -euo pipefail
repo=Retengart/dwarfs-studio
out=${1:?expected a new directory for the baseline}
version=$(cargo metadata --locked --format-version 1 --no-deps | jq -er '.packages[0].version')
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[1-9][0-9]*)?$ ]]
tags=$(gh api --paginate "repos/$repo/releases?per_page=100" | jq -ser --arg version "$version" '
    def parts: split(".") | map(tonumber);
    ($version | split("-")[0] | parts) as $target |
    ([.[][] | select(.draft == false and .prerelease == false) | .tag_name
        | select(test("^v[0-9]+[.][0-9]+[.][0-9]+$"))
        | select((.[1:] | parts) < $target)]
    | max_by(.[1:] | parts) // error("No earlier stable release found")) as $stable |
    # Only a final version can have a matching candidate. Compare performance
    # against the previous stable release regardless of candidate availability.
    ([.[][] | select(.draft == false and .prerelease == true) | .tag_name
        | select(startswith("v" + $version + "-rc."))
        | select(test("^v[0-9]+[.][0-9]+[.][0-9]+-rc[.][1-9][0-9]*$"))]
    | max_by(split(".")[-1] | tonumber) // "") as $rc |
    [$stable, $rc] | @tsv
')
read -r stable candidate <<<"$tags"
fetch() {
    curl -fsSL --retry 3 --proto '=https' --proto-redir '=https' --max-time 120 \
        "https://github.com/$repo/releases/download/$tag/$1" -o "$1"
}
download_release() (
    local tag=$1
    echo "Testing $version against $tag"
    mkdir "$2"
    cd "$2"
    shift 2
    fetch SHA256SUMS
    fetch SHA256SUMS.sigstore.json
    cosign verify-blob SHA256SUMS --bundle SHA256SUMS.sigstore.json \
        --certificate-identity "https://github.com/$repo/.github/workflows/release.yml@refs/tags/$tag" \
        --certificate-oidc-issuer https://token.actions.githubusercontent.com
    for edition in system bundled; do
        for ext in "$@"; do
            file="dwarfs-studio-$edition-${tag#v}-linux-x86_64.$ext"
            fetch "$file"
            awk -v file="$file" '$2 == file' SHA256SUMS | sha256sum --check --strict -
        done
    done
    printf '%s\n' "${tag#v}" > VERSION
)
download_release "$stable" "$out" bin deb rpm pkg.tar.zst
if [[ -n $candidate ]]; then
    download_release "$candidate" "$out/rc" deb rpm pkg.tar.zst
fi
