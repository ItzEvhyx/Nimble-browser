# Supply chain and release evidence

## What runs

[Supply chain](../.github/workflows/supply-chain.yml) runs on pull requests to main, pushes to main, daily, on manual request and as a required predecessor of the release audit. The [scan script](../scripts/check-supply-chain.sh) requires a full Linux x86_64 checkout. It checks the SHA-256 digests of the Gitleaks and cargo-audit archives before extracting the selected binaries into a private temporary directory.

- Gitleaks checks patches on all available refs, the non-ignored working snapshot, commit messages and tag contents. Inline skip comments are disabled. [Reviewed exceptions](../.gitleaks.toml) bind a rule, path and exact synthetic value or HTML shortcut together. A positive control requires detection of a different synthetic value inside a covered file. Never attach unredacted results to a ticket. Revoke and rotate a confirmed credential at its provider immediately, assess use and coordinate cleanup separately.
- npm audit covers development packages and fails for low severity or higher. cargo-audit fails on vulnerabilities, unsoundness and yanked crates. Review maintenance warnings for every release. The project has no Python dependency manifest. Add a Python dependency audit if that changes.
- [Dependabot](../.github/dependabot.yml) proposes weekly npm, Cargo and GitHub Actions changes after this configuration reaches the default branch. Verify the publisher and new commit or archive digest before accepting each update. The workflow tests require full SHA references for external actions and restrict write permissions by job.
- Node 24.24.0 and Rust 1.99.1 are pinned for builds. Keep the application manifests and lockfiles together. Install npm inputs with lifecycle scripts disabled. Cargo build, test and lint commands must use the lockfile. Native system packages, Python patch versions, hosted runner images, WebViews, timestamps and code signatures can still vary.

## Local checks

Use Python 3.11 or later, Git, GNU tar, curl, Node, npm and the Rust toolchain. The audit contacts the publishers, npm registry, RustSec and crates.io. Secret scanning is local.

```bash
python3 -B -m unittest discover -s tests -p 'test_supply_chain.py'
bash scripts/check-supply-chain.sh
python3 scripts/release-sbom.py > /tmp/nimble.cdx.json
```

[The generator](../scripts/release-sbom.py) emits deterministic CycloneDX 1.6 JSON for all locked npm and Cargo packages. It includes version, package URL and registry checksum. Optional, test, build and other platforms' inputs are included. This inventory cannot establish which code is linked in an individual binary. Use the per-target engine reports and native package inspection alongside it.

## GitHub controls and publication

On 2026-12-20 the live main ruleset blocked deletion and non-fast-forward updates with no bypass actors. The personal repository had one human with write access. The production environment accepts only tags matching `v*`, requires approval by the repository owner and disables administrator bypass. The owner may approve their own deployment. Ordinary direct pushes to main remain possible.

1. Verify maintainer two-factor authentication separately. Add an independent reviewer before requiring a second person to approve each change. Once available, require a pull request, an approving review, dismissal of stale approvals and independent environment approval. Require the CI checks only after checking their actual hosted names and results.
2. Before approving a deployment, verify that the tag points to the reviewed revision, check workflow and dependency changes, and confirm signing material is scoped to the protected environment. See [signing operations](signing.md). Never approve a release based only on a tag name.
3. Publication creates `nimble.cdx.json` before generating and signing the checksum list. The verifier checks the signed list, recomputes the inventory, compares bytes and requires an inventory checksum entry. The publishing job alone receives release, attestation and OIDC write permissions. It submits provenance for the final artifact set and a separate SBOM attestation for binaries before uploading release assets. See [GitHub artifact attestation guidance](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations).
4. On a clean machine verify the published signatures, compare the inventory against the exact tagged source, then run the following on each downloaded binary. Inspect the signer workflow, source revision, tag, subject digest and predicate, and retain the verification results with the release record.

```bash
gh attestation verify "$BINARY" --repo ItzEvhyx/Nimble-browser --signer-workflow ItzEvhyx/Nimble-browser/.github/workflows/release.yml
gh attestation verify "$BINARY" --repo ItzEvhyx/Nimble-browser --signer-workflow ItzEvhyx/Nimble-browser/.github/workflows/release.yml --predicate-type https://cyclonedx.org/bom
```

Hosted attestation verification, a second independent unsigned build comparison and platform signing checks remain open. No SLSA level or byte-identical binary claim is made.
