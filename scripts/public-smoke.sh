#!/usr/bin/env bash
# Developer smoke test; jq is not a Forge runtime dependency.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
if (( $# != 1 )); then
  printf 'Usage: bash scripts/public-smoke.sh /absolute/path/to/forge\n' >&2
  exit 2
fi
bin=$1
[[ $bin == /* && -f $bin && -x $bin ]] || { printf 'Expected absolute executable path\n' >&2; exit 2; }
command -v jq >/dev/null || { printf 'jq is required for this smoke check\n' >&2; exit 2; }
fixture=examples/first-run/checkout.rs
hash=$(sha256sum -- "$root/$fixture")
hash=${hash%% *}
"$bin" --version
result=$("$bin" code --root "$root" context --symbol calculate_total --no-graph --json -- "$fixture")
jq -e --arg hash "$hash" --arg path "$fixture" '
  .source_sha256 == $hash and .file_path == $path and
  .graph_status == "disabled" and .language == "rust" and
  (.skeleton | contains("calculate_total"))
' <<<"$result" >/dev/null
after=$(sha256sum -- "$root/$fixture")
[[ ${after%% *} == "$hash" ]] || { printf 'Source fixture changed\n' >&2; exit 1; }
printf 'PASS: source-bound read-only signature probe; not a full runtime or agent test\n'
