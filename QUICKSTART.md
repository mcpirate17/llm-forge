# Quickstart

## Build from source

Use a Linux checkout owned by your user. Install Git, Make, a native compiler
and linker, and rustup from its official distribution. The pinned toolchain is
Rust 1.98.0. See [installation](docs/install.md).

```sh
git clone https://github.com/mcpirate17/llm-forge.git
cd llm-forge
rustup toolchain install 1.98.0
make install
export PATH="$PWD/target/install/bin:$PATH"
forge --version
```

This installs inside the checkout by default, with no Python or Node runtime
requirement for the executable. A clean build can take substantial time and
disk space. Do not use sudo to install Forge.

No Linux workstation? Use the [cloud development guide](docs/cloud-development.md).

## Inspect a function

```sh
forge code --root "$PWD" context --symbol calculate_total \
  --no-graph --json -- examples/first-run/checkout.rs
```

Look for the signature, source SHA-256 and graph_status "disabled". The result
is context, not executable source. No agent, model, graph or daemon is needed.
For a scripted check, install jq and run:

```sh
bash scripts/public-smoke.sh "$PWD/target/install/bin/forge"
```

A pass proves the source-bound fixture probe, not the full runtime or client
integration. Use an absolute project root and root-relative file path to
inspect your own code.

## Integrate (optional)

Follow [agent installation](AGENT-INSTALL.md) and [integration setup](docs/getting-started.md).
Start with read-only inspection. Preview settings changes and ask for operator
approval before applying. If harness preflight fails, do not disable isolation.

To remove Forge, stop its services and roll back its own client bindings first;
then remove the dedicated installation prefix if no longer needed. Preserve
unrelated configuration and shared Cargo caches. See [installation](docs/install.md).
