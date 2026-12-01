#!/usr/bin/env bash
# Local candidate packaging only: never tag, push, or publish.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
if (( $# != 1 )); then
  printf 'Usage: bash scripts/package-public-release.sh /absolute/new-output-directory\n' >&2
  exit 2
fi
out=$1
[[ $out == /* && ! -e $out && ! -L $out ]] || { printf 'Output must be a new absolute directory\n' >&2; exit 2; }
[[ $(uname -s) == Linux ]] || { printf 'Linux build host required\n' >&2; exit 2; }
arch=$(uname -m)
[[ $arch == x86_64 || $arch == aarch64 ]] || { printf 'Unsupported candidate architecture\n' >&2; exit 2; }
cd "$root"
[[ -z $(git status --porcelain --untracked-files=all) ]] || { printf 'Committed clean checkout required\n' >&2; exit 2; }
head=$(git rev-parse HEAD)
version=$(awk '/^version = "[0-9]+\.[0-9]+\.[0-9]+"$/ {gsub(/"/,"",$3); print $3; exit}' native/forge-cli/Cargo.toml)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { printf 'Cannot identify CLI version\n' >&2; exit 2; }
make local-verify
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
make install INSTALL_ROOT="$stage/install"
name="llm-forge-$version-${head:0:12}-linux-$arch"
bundle="$stage/$name"
mkdir -p -- "$bundle/bin" "$bundle/examples/first-run" "$bundle/scripts"
install -m 0755 "$stage/install/bin/forge" "$bundle/bin/forge"
install -m 0644 LICENSE "$bundle/"
install -m 0644 examples/first-run/checkout.rs "$bundle/examples/first-run/"
install -m 0755 scripts/public-smoke.sh "$bundle/scripts/public-smoke.sh"
"$bundle/bin/forge" --version > "$bundle/VERSION.txt"
printf '%s\n' "$head" > "$bundle/SOURCE_COMMIT"
printf '%s\n' 'Local release candidate; not a portability or security attestation.' 'Run: bash scripts/public-smoke.sh "$PWD/bin/forge" (requires jq)' 'Docs: https://github.com/mcpirate17/llm-forge' > "$bundle/README.txt"
bash "$bundle/scripts/public-smoke.sh" "$bundle/bin/forge"
[[ $(git rev-parse HEAD) == "$head" && -z $(git status --porcelain --untracked-files=all) ]] || { printf 'Checkout changed during packaging\n' >&2; exit 1; }
make local-verify
tar -C "$stage" -czf "$stage/$name.tar.gz" "$name"
(cd "$stage" && sha256sum -- "$name.tar.gz" > SHA256SUMS)
mkdir -- "$out"
mv -- "$stage/$name.tar.gz" "$stage/SHA256SUMS" "$out/"
printf 'Local candidate only: %s/%s.tar.gz\n' "$out" "$name"
