#!/usr/bin/env bash
# Explicit operator-invoked validation; never push, publish, or change client settings.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
if (( $# > 1 )) || [[ ${1:-} != "" && ${1:-} != --full ]]; then
  printf 'Usage: bash scripts/cloud-verify.sh [--full]\n' >&2
  exit 2
fi
[[ $(uname -s) == Linux ]] || { printf 'Linux required\n' >&2; exit 2; }
for command in git make rustup cargo jq cc; do
  command -v "$command" >/dev/null || { printf 'Missing prerequisite: %s\n' "$command" >&2; exit 2; }
done
cd "$root"
[[ -z $(git status --porcelain --untracked-files=all) ]] || { printf 'Clean committed checkout required\n' >&2; exit 2; }
rustup toolchain install 1.98.0 --profile minimal --component rustfmt --component clippy
make install INSTALL_ROOT="$root/target/install"
bash scripts/public-smoke.sh "$root/target/install/bin/forge"
if [[ ${1:-} != --full ]]; then
  printf 'Build and public CLI smoke only; full local verification not requested.\n'
  exit 0
fi
git fetch origin refs/heads/main:refs/remotes/origin/main
for crate in forge conductor-native slop-core product-value; do
  cargo +1.98.0 fetch --locked --manifest-path "native/$crate/Cargo.toml"
done
audit_root="$(git rev-parse --absolute-git-dir)/forge-tools/public-audit"
cargo +1.98.0 install --locked --version 0.22.2 --root "$audit_root" cargo-audit
export PATH="$audit_root/bin:$PATH"
cargo audit --version | grep -E '0\.22\.2$'
make local-check
# A moved integration branch invalidates the receipt, rather than reusing it.
git fetch origin refs/heads/main:refs/remotes/origin/main
make local-verify
printf 'Required local-check/verify completed for the current checkout and fetched base.\n'
