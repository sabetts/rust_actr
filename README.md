# actr7.x_rust

A Rust port of the ACT-R 7 single-threaded kernel. It reproduces ACT-R's
execution traces and speaks ACT-R's RPC protocol, so an existing ACT-R client
(e.g. the Python `actr.py`) can connect unchanged — the one divergence being
that arbitrary Lisp cannot be executed.

This is a vibe coded project. Reading the source code is considered
harmful to your health. Please wear appropriate PPE.

## Layout

| path | what |
|---|---|
| `rust_actr7/` | the crate, `actr-engine` (`actr_engine` in code) |
| `rust_actr7/src/` | engine (`engine/`), s-expression reader, model loader, RNG, RPC server, wasm ABI, native GUI (`env/`, feature `env`) |
| `rust_actr7/src/bin/actr.rs` | CLI: `actr run <model>`, `actr server [--env [model]]`, `actr env` |
| `rust_actr7/tests/` | integration suites (below) |
| `rust_actr7/fixtures/` | test oracles + regen scripts — see `fixtures/README.md` |
| `rust_actr7/web/` | browser (wasm) build of the Units 1-8 tutorial page, with Node/Playwright smoke tests and a Pages workflow — see `web/README.md` |
| `rust_actr7/python/` | in-process Python interface (`import rust_actr`) — see `python/README.md` |
| `benchmarking/` | Lisp-vs-Rust-vs-Python benchmark harness — see `benchmarking/README.md` |
| `benchmarking/published_benchmarks/` | published per-platform benchmark reports served by GitHub Pages |
| `actr7.x/` | upstream Lisp ACT-R sources (reference/regen; tests use vendored copies) |
| `contrib/` | local unpacked GUI crate sources (untracked, not part of the engine) |
| `PORTING-NOTES.md` | non-obvious ACT-R/Lisp behaviors the port must match |

## Build and test

```sh
cd rust_actr7
cargo test                       # no SBCL or actr7.x checkout needed; regen does
cargo run -- run <model.lisp>
cargo run -- server              # RPC dispatcher, one shared model session
cargo run --features env -- server --env  # dispatcher + attached native GUI
cargo run --features env -- env  # native GUI, auto-connects via ~/act-r-*.txt
cargo run --features env -- env --connect 127.0.0.1:2650  # explicit address
```

## Python interface

`rust_actr7/python` provides an in-process PyO3 binding:

```python
import rust_actr as actr

m = actr.Model("count")
m.chunk_type("goal", "state")
start = m.add_chunk("start", "goal", state="start")
m.add_production("""
(p finish
   =goal> state start
   ==>
   =goal> state done)
""")
m.goal_focus(start)
print(m.run(1.0))
```

Build and install it with maturin; see `rust_actr7/python/README.md`.

## RPC custom modules

The RPC server implements `define-module`/`undefine-module`, so the stock
`actr.py` client can register external modules. The vendored `goal.py` and
`simple_declarative.py` examples run against `actr server`, including
replacement of the built-in goal and declarative modules.

Synchronous data callbacks (`create`, `query`, `params` get) cannot issue
nested ACT-R commands; deferred callbacks (`reset`, `notify-on-clear`, `update`,
`run-start`, `run-end`, `request`, `buffer-mod`) can. `search`, `offset`,
`warning`, and `delete` are accepted but not invoked by the engine yet. See
`planning/RPC-MODULES-WORK.md` for the supported surface and remaining gaps.

## Benchmarks

`benchmarking/` runs paired comparisons: `lisp` vs `rust` over the same stock
RPC client, and `lisp-native` vs the in-process `rust_actr` Python binding.
The native Lisp path loads the model and task directly in SBCL without a
dispatcher. It covers synthetic feature probes and all real-model scenarios,
including the full-stack battery.

Published per-platform reports:

<https://sabetts.github.io/rust_actr/benchmarks/>

```sh
python benchmarking/run.py --engine all --graphs # all four backends + graphs
python benchmarking/run.py --engine lisp         # start a Lisp server, run it
python benchmarking/run.py --engine rust         # same client, Rust server
python benchmarking/run.py --engine lisp-native  # Lisp task in SBCL, no RPC
python benchmarking/parity.py                    # verify synthetic traces match
python benchmarking/verify_scenarios.py          # verify RPC work matches
python benchmarking/verify_native_scenarios.py   # verify native pair work matches
python benchmarking/graph.py benchmarking/results/<timestamp>  # HTML/SVG report
python benchmarking/publish.py --platform windows --results benchmarking/results/<timestamp>
```

On Windows, `cargo build --release` writes
`rust_actr7\target\release\actr.exe`; the harness resolves it automatically, so
`python benchmarking\run.py --engine all` works from PowerShell. `sbcl` must be
on `PATH`, and `--pin-cpu` is Linux-only. Linux and macOS use the same commands
with their platform's SBCL installation.

See `benchmarking/README.md` for workloads, methodology, and the baseline
results.

## Tests

Two static oracles, one `#[test]` per case and one Rust file per ACT-R ref:

- `tests/cases/<name>.rs` — the driver for one `test-models` ref;
  `tests/cases/<name>.ref` is the expected output. `tests/cases/mod.rs` is the
  flat index; `case_files_cover_every_ref` keeps refs, files, and index in
  sync. Out-of-scope cases are `#[ignore = "reason"]`; that ignored set *is*
  the remaining work.
- Source-echo cases verify the vendored tutorial sources: five replay the
  original `(read f)` logic with the engine's Lisp reader, 173 use
  `source_case!` / `SourceCase` line presence, and 11 use small custom
  transforms. Four refs that scrape `core-modules/audio.lisp`/`vision.lisp`
  stay ignored pending engine-level chunk-type assertions.
- `tests/extra_traces.rs` — project-authored scenarios, byte-exact.
- `tests/full_detail.rs` — SBCL-captured maximal-detail traces, byte-exact.
- `tests/draws.rs` — SBCL-captured `act-r-random`/`act-r-noise` sequences.
- `tests/surrogates.rs` — project-authored traces for the blocked
  solution-source cases (categorize, Zbrodoff retrieval, choice).
- `tests/params.rs` — every corpus `sgp` key is classified.
- `tests/errors.rs`, `tests/rpc_conformance.rs` — error paths and the gated RPC
  surface: the 20-model `rpc_conformance` gate plus `rpc_goal_conformance` and
  `rpc_declarative_conformance`.

`python tools/list-ignored.py` prints the current ignored-case list (both
`ignored_case!` stubs and direct `#[ignore]` annotations); `--counts` groups by
reason and `--reason TEXT` / `--case TEXT` filter it.

Refs and model/task/tutorial sources are vendored (`tests/cases/*.ref`,
`fixtures/models/`), so the default `cargo test` needs no `actr7.x` checkout.
Fixtures and comparison rules are documented in `rust_actr7/fixtures/README.md`
and `rust_actr7/fixtures/regression/README.md`.

## Conventions

- The `.ref`/`.trace` outputs are the oracle: match them, even where they
  contradict current ACT-R source.
- Promote a case by removing its `#[ignore]`; keep `cargo test` green.
- Log a non-obvious behavior in `PORTING-NOTES.md`, tied to a source line.
