# Cloud development and validation

Forge's source build does not require a local desktop. Use a Linux development
environment with the pinned Rust toolchain, enough disk/RAM and access to
Cargo dependencies. The development container is a convenience, not a
release image or an isolation test environment. Its base image and OS
packages can change; the Rust toolchain is pinned.

## GitHub Codespaces

1. Sign in to GitHub in a browser. Open the branch you intend to validate.
2. Choose Code, Codespaces, and create a codespace for that branch.
   A larger machine with at least 16 GiB RAM and generous disk is preferable
   for compiling; full checks may need substantially more space. Check the
   account's compute/storage allowance before selecting a machine.
3. Open the web editor's terminal. The checked-in devcontainer configuration
   installs the Linux compiler prerequisites and Rust 1.98.0. It does not
   automatically build, run Forge, expose a port or install a coding agent.
4. Run the explicit CLI build and smoke:

```sh
git status --short
bash scripts/cloud-verify.sh
```

The script installs/checks the pinned toolchain, builds the CLI and asserts
the source-bound demo. It does not produce the full verification receipt.
For the full gate on a capable environment:

```sh
bash scripts/cloud-verify.sh --full
```

Full mode fetches the locked dependencies and current origin/main, installs
the documented cargo-audit version into the repository's Git metadata
directory, then runs make local-check and make local-verify. It fetches
origin/main again before verification so a moving base cannot be ignored.
It never opens a PR, pushes or merges.

If a required check fails, retain its actual error and logs. Do not weaken
the base policy or treat a smoke pass as a full gate pass.

## Supplemental hosted smoke

The public-onboarding trial workflow uses a standard Linux GitHub-hosted
runner, read-only repository permissions and the same explicit smoke command.
It runs on pushes to the public-readiness branch (and can be manually
dispatched once available on the default branch). It has no release upload,
secrets, PR creation or merge step. Its output is only a direct CLI build and
demo check, never the full source-bound gate. Keep the existing local
verification requirement.

## Full VM versus development container

Codespaces runs a development container on a VM. It is useful for compiling
and testing direct CLI operations, but systemd user services, Landlock ABI,
seccomp notifications, cgroup delegation and some integration tests may be
unavailable in that container. Use a suitably configured Linux VM with a real
user manager and supported kernel for harness testing. Run the documented
harness preflight before launch; do not use privileged containers or disable
confinement to make checks pass.

Live Codex/Claude Code and provider benchmark runs require the respective
installed, authorized client and model. Do not store API keys, access tokens or
private transcripts in Git, in public logs, or in the development container
configuration.

Stop the codespace when done and delete it when no longer needed; GitHub
meters active compute and retained storage separately.

[Official Codespaces setup](https://docs.github.com/en/codespaces/developing-in-a-codespace/creating-a-codespace-for-a-repository) ·
[GitHub Codespaces billing](https://docs.github.com/en/billing/concepts/product-billing/github-codespaces) ·
[Local checks](local-checks.md) · [Harness](native-harness.md).
