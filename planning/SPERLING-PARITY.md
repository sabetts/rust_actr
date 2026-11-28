# Sperling Lisp/Rust trace parity

Status: open. `real-sperling` is in the benchmark suite, but excluded from the
default trace gate. Outcomes and trial counts match.

## Finding

Live text-window auto-stuff selects different locations:

- Lisp: `VISUAL-LOCATION1`
- Rust: `VISUAL-LOCATION4`

First trace divergence is at `t=0.000`. Trial 2 model time is Lisp 3460 ms vs
Rust 3560 ms. Deterministic parity stimuli still reproduce it, so it is not
task RNG.

## Prerequisites already fixed

- `schedule-event-relative :time-in-ms` (`e2e06c6`)
- RPC yield on model-fired commands (`4b64e20`)

## Reproduce

```powershell
python benchmarking\parity_scenarios.py --workload real-sperling
python rust_actr7\fixtures\differential\run_cases.py --server both --isolate --case probe-live-text-array --verbose
```

## Investigate

Add a temporary diagnostic (or extend the probe) that prints, for both engines:

- every feature: name, value, screen-x/y, width, height, tstamp, `new` state
- `newest_feature` candidate set under `screen-x lowest :attended new`
- sorted candidate names
- RNG draw index and selected name

Compare immediately after `install-device`/auto-stuff, before productions run.
`probe-live-text-array` currently strips IDs, so it does not catch this.

## Hypotheses

1. Text feature creation/naming order differs:
   `push_text_item` vs Lisp `build-string-feats`/`nreverse`.
2. Geometry/rounding makes `screen-x lowest` choose a different column.
3. Candidate filtering differs: `new`, tstamp, `:attended new`, onset span.
4. RNG draw state differs at auto-stuff.

Most likely: feature order/names or candidate filtering.

## Fix constraints

- Fix the engine; do not normalize location IDs or weaken parity.
- If feature numbering changes globally, existing traces must stay byte-exact
  or any update must be explicitly justified.

## Tests

- Upgrade `probe-live-text-array` to compare raw IDs/selection, or add
  `probe-live-text-selection`.
- Add `real-sperling` to `DEFAULT_WORKLOADS` in
  `benchmarking/parity_scenarios.py`.
- Update `planning/PORTING-NOTES.md` #380 and `benchmarking/README.md` to
  remove the known-gap note.

## Verify (serial; port 2650)

```powershell
python benchmarking\parity_scenarios.py --workload real-sperling
python rust_actr7\fixtures\differential\run_cases.py --server both --isolate --case probe-live-text-array --verbose
python rust_actr7\fixtures\differential\run_cases.py --server both --isolate
cargo test
python benchmarking\parity_scenarios.py
```

## Commits

1. `engine: match live text feature selection` — fix plus focused test.
2. `tests: make Sperling trace parity strict` — probe, default gate, docs.

Done when Sperling trace parity passes and all 20+ differential cases remain
`DIFF-OK`.
