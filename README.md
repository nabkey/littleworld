# Little World

An island simulation where every inhabitant is steered by a small recurrent neural
network. Bodies forage for grain and fruit, raise dependent children, give and take
food, fight, and make sounds. None of that behaviour is scripted. Minds are inherited,
with mutation and crossover, by whoever manages to have children, and each mind keeps
adjusting itself during its life.

The simulation is deterministic: the same config and seed give the same world.

**See it live: <https://littleworld.nabkey.com>.** An interactive explainer where evolved
minds run in your browser: a live island, a mind taken apart while it thinks, evolution,
the hunger call that emerged, and a lab for experimenting on one mind yourself.

## Crates

| Crate | What it is |
|---|---|
| `tank-sim` | World rules: terrain, seasons, food and decay, bodies, children, sound, scent and voice fields. Pure and deterministic. |
| `tank-brain` | The `neural2` mind: observation encoding, the recurrent network, within-life plasticity, genomes and their mutation and crossover. |
| `tank-probe` | Scripted test arenas that put one genome in a controlled situation and measure what it does. Also the single-mind lab harness. |
| `tank-observe` | Reads a running world and detects groups, relations, trade and conflict; writes the chronicle. |
| `tank-proto` | Messages between the server and the viewer. |
| `tank-server` | The `tank` binary: runs a persistent world with checkpoints and streams it to the viewer. |
| `tank-viewer` | Browser viewer (Rust compiled to WebAssembly). |
| `tank-cli` | Headless tools: snapshots, timelapses, summaries, probes, genome tools, Evolution Strategies training. |
| `tank-lab` | WebAssembly bindings for running one mind, or a small island, inside a web page. |

## Build

Needs the Rust toolchain in `rust-toolchain.toml`. The viewer also needs the
`wasm32-unknown-unknown` target and `wasm-bindgen-cli` (and optionally `wasm-opt`).

```sh
cargo build --release
scripts/build-viewer.sh          # builds crates/tank-viewer/dist
```

## Run

```sh
# A live world, viewed at http://127.0.0.1:7070
target/release/tank serve --run runs/my-run

# Headless
target/release/tank-cli default-config > my.toml   # every tunable, with defaults
target/release/tank-cli run --help
target/release/tank-cli snapshot --help
target/release/tank-cli probe --help
```

A run directory holds its config, checkpoints and telemetry; `tank serve` resumes it if
it exists.

## Checks

```sh
scripts/check.sh    # fmt, crate layering, file sizes, clippy -D warnings, tests, wasm clippy
git config core.hooksPath .githooks   # fast pre-commit checks
```

The pure crates (`tank-sim`, `tank-brain`, `tank-observe`, `tank-probe`) ban `HashMap`, clocks,
environment access and IO through `crates/pure.clippy.toml`, to keep worlds
reproducible.
