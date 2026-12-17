# Release procedure

## Repository setup

Protect main and restrict creation, update and deletion of v* tags to release maintainers. Require review of workflow changes. Enable private security reports. Review MIT attribution and the generated dependency notices before each release. No publishing token or persistent signing key belongs in this repository.

## Prepare

1. Review the dependency graph, third-party notices, changes to scripts and the [security model](../SECURITY.md).
2. Update the package version and Cargo.lock. Use a stable numeric version such as 0.1.0. Commit the reviewed version change before packaging. Run `mise run check`, `mise run coverage` and `mise run package`.
3. Inspect the archives in dist/release/VERSION. Run `mise exec -- betterleaks git . --redact` to check the available history before the first push. The binary archive contains the executable, icon, desktop entry and documentation. Install DwarFS separately. Build the source archive in a clean directory and test Wayland, X11, cancellation, extraction and a read-only mount.
4. After review, create the matching protected vX.Y.Z tag on the approved commit. Pushing this tag starts the [release workflow](../.github/workflows/release.yml).

## Automation

The build job reuses CI with read-only permissions. It checks that the tagged commit belongs to main, validates the tag against Cargo metadata and uploads unsigned archives and a SHA-256 manifest. The signing job downloads only those outputs, reconstructs the manifest, compares it and signs the three files with keyless Cosign. It verifies each bundle against the exact repository, workflow, tag and GitHub OIDC issuer. GitHub also records a build provenance attestation for the two archive digests. This uses public Sigstore infrastructure. The signing identity and artifact digest may be public.

A separate write-enabled job creates a **draft** with six assets. It does not check out project code. Verify all bundles with the [verification guide](verification.md), confirm the tag and commit, and review the release notes before manually publishing. If a check fails, investigate it before retrying. Do not overwrite or move a published tag.
