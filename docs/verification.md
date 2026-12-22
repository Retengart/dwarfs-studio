# Verify a release

Obtain Cosign 3.1.7 from a trusted source. Determine the repository owner, repository name and tag independently of the download. This example verifies the System archive for v1.0.0-rc.1. For a different download, set the tag and file name to match it.

Download the desired file and the adjacent file ending in `.sigstore.json`. Run the following in Bash from the download directory.

```bash
set -euo pipefail
REPO=Retengart/dwarfs-studio
tag=v1.0.0-rc.1
file="dwarfs-studio-${tag#v}-linux-x86_64.tar.gz"
cosign verify-blob "$file" \
  --bundle "$file.sigstore.json" \
  --certificate-identity "https://github.com/$REPO/.github/workflows/release.yml@refs/tags/$tag" \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

Require a successful exit before unpacking, installing or running the file. Use the same procedure with each file and its own bundle. Replace VERSION with the tag without the leading v.

- `dwarfs-studio-VERSION-linux-x86_64.tar.gz` uses installed DwarFS tools.
- `dwarfs-studio-VERSION-linux-x86_64-bundled.tar.gz` embeds Universal.
- `dwarfs-studio-EDITION-VERSION-linux-x86_64.EXT` is the standalone executable, AppImage or native package. Use `system` or `bundled` for EDITION and `bin`, `AppImage`, `deb`, `rpm` or `pkg.tar.zst` for EXT.
- `dwarfs-studio-VERSION-source.tar.gz` contains Studio and its packaging code.
- `dwarfs-studio-VERSION-dwarfs-sources.tar.gz` contains upstream sources for the bundled edition.

Verify `SHA256SUMS` with its own bundle. Compare the first line (`# commit SHA`) with the release commit and the REVISION file in the source and binary documentation. Check all files by running `sha256sum --check SHA256SUMS` in a directory containing the four archives, two standalone binaries and eight packages. UPX integrity checks do not authenticate the publisher.

Stop if the identity, issuer, signature or digest does not match. Local archives produced by `mise run package` have no GitHub identity. Their checksums alone do not authenticate the publisher.

[Sigstore verification reference](https://docs.sigstore.dev/cosign/verifying/verify/)

## Verify build provenance

For a release built by GitHub Actions, verify the file digest against the GitHub attestation in addition to the signature. Use the same trusted tag, repository and file selected above.

```bash
gh attestation verify "$file" --repo "$REPO" \
  --signer-workflow "$REPO/.github/workflows/release.yml" \
  --source-ref "refs/tags/$tag" --deny-self-hosted-runners
```
