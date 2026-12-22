# What a user gets from Forge

`measure_user_value` reports how large Forge's code views are compared with whole
files, and how long each hook delays a tool call. It is a Linux-only tool that is not
part of the shipped `forge` command. It runs for under a minute, and its report names
no host path.

```sh
cargo +1.98.0 build --release --locked -p forge-product-value --target-dir "$OUT/target"
"$OUT/target/release/measure_user_value" --repo "$CLONE" --forge "$FORGE" \
  --output "$OUT/user-value.json"
```

- `$CLONE` is a disposable clone, because hooks write session state into it.
- `$FORGE` is the absolute path of the `forge` binary to measure.
- `$OUT` is a directory outside the checkout.
- Use an otherwise idle machine, because the delays are wall time.

Add `--transcript SESSION.jsonl` to run every Bash result of one Claude Code session
through the trimming hook and report how many bytes it removes. Only sizes are
reported. The figure is an upper limit: Claude can still open the saved full output.

Current results are on [the performance page](../../docs/performance.md).
