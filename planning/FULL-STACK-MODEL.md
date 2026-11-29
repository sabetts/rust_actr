# Full-stack ACT-R battery

The `full-stack-battery` workload is a project-authored model plus a Python task
runner. It runs a multi-modal sequence in one model session so that module
interactions, learning, and production compilation are measured together.

Files:

- `benchmarking/models/full-stack-model.lisp` - model
- `benchmarking/models/full-stack-helpers.lisp` - numeric similarity hook
- `benchmarking/full_stack.py` - task runner
- `benchmarking/scenarios.py` - registers `full-stack`
- `benchmarking/workloads.py` - registers `full-stack-battery`

## Design

One block resets once, then runs one cycle of nine trials without resetting.
The task runner owns the window, sounds, deadlines, responses, reward calls,
and trial sequencing. The model owns buffers, productions, DM, subsymbolic
parameters, utility learning, and compilation.

The default workload uses `repeats=3`, `warmup=0`. Each repeat is a fresh block:
the task clears and rebuilds the window, resets task state, and reinstalls the
window device after `reset`. The model's `reset` restores DM and drops compiled
productions, while learned production utilities persist across blocks.

Parity and verification use one block (`--repeats 1`), so the trace gate remains
the same nine-trial sequence.

### Repeated blocks vs multiple cycles

- A **repeat** is a fresh block: reset, clear/rebuild the window, run nine
  trials, then stop. The default benchmark runs three repeats.
- A **cycle** is another nine-trial sequence inside one block without a model
  reset. It preserves learning and compilation. The stable battery uses one
  cycle per block.
- `full-stack-multicycle` is the stable two-cycle parity target. It runs nine
  trials in cycle 1 and seven non-visual trials in cycle 2 (`click`/`visual`
  are skipped). Production compilation remains enabled.
- `full-stack-multicycle-full` is the full-cycle parity target. It runs all
  nine trials in both cycles, installs the device and starts the hand once, and
  re-adds the button at a new x-position each cycle. It is in the default gate
  with production compilation disabled; the reduced multicycle target covers
  compilation across cycles.

## Trial types

| Trial | Engine surface |
|---|---|
| `click` | Window button, visual-location, move-attention, cursor movement, `click-mouse`, button callback |
| `visual` | Text window, visual-location, move-attention, manual `press-key`, scheduled deadline |
| `audio` | Digit sound, aural-location/aural, retrieval, vocal `speak` |
| `memory` | Paired-associate retrieval, spreading activation, imaginal, manual key response |
| `partial` | Declarative partial matching (`:mp`) over magnitude chunks |
| `blend` | `blending` extra, `blending` buffer, numeric weighted-average blending |
| `decision` | Procedural partial matching (`:ppm` + numeric `:sim-hook`), task reward, utility learning |
| `practice` | Retrieval + key chain repeated for production compilation |

## Feature manifest

| Feature | Where exercised |
|---|---|
| Goal buffer, retrieval, imaginal | memory, partial, practice |
| Vision: text/location/attention | visual |
| Manual: keypress | visual, memory, decision, practice |
| Manual: mouse cursor/click | click |
| Window button callback | click |
| Audio: digit/location/attention | audio |
| Vocal: speak | audio |
| Window and scheduled timing | visual deadline via `run-full-time` |
| Declarative partial matching | partial trial (`:mp` enabled only for the trial) |
| Procedural partial matching | decision trial (`:ppm` + `:sim-hook` enabled only for the trial) |
| Blending | blend trial (`require-extra "blending"`, `:blt t`, activation noise on) |
| Base-level learning | associated and target chunks across trials |
| Spreading activation | memory retrieval from the goal cue |
| Activation noise | global `:ans` for visual/audio/memory/partial/blend/decision trials |
| Utility learning | task `trigger_reward` after decision trials |
| Production compilation | repeated practice chain (`:epl t`) |
| SGP runtime changes | `:mp`, `:ppm`, and `:sim-hook` toggled around their trials |

## Deliberate limits

- The full-cycle target disables production compilation. Enabling it exposes a
  compiled-production LHS read-order difference (Lisp reads retrieval before
  aural; Rust reads aural first). Names, model times, and outcomes still match.
  See `planning/FULL-STACK-DIVERGENCES.md`.
- `:pct nil` suppresses production-compilation detail. Compilation still runs
  and is exercised by the practice chain, but the detailed `(P NAME ...)`
  message wrapping is a known Lisp/Rust trace-format difference.
- The blend trial is a continuous estimate, so its `correct` flag means
  ?blending produced a value,? not ?the value equals 2.0.? Lisp and Rust
  produce the same value with activation noise enabled.
- Conflicting extras are not in this core run: `adaptive-noise`,
  `base-level-inhibition`, `spacing-effect`. They need separate variants.
- Unsupported or loudly-refused features stay out: `:pas`,
  `:randomize-time`, `:auto-attend`, `:vidt`, `:optimize-visual nil`.

## Verification

```powershell
python benchmarking\run.py --engine all --workload full-stack-battery
python benchmarking\verify_scenarios.py --workload full-stack-battery
python benchmarking\parity_scenarios.py --workload full-stack-battery
python benchmarking\parity_scenarios.py --workload full-stack-multicycle
python benchmarking\parity_scenarios.py --workload full-stack-multicycle-full
python benchmarking\verify_scenarios.py --workload full-stack-multicycle-full
```

`full-stack-battery` uses one block for parity and three blocks for normal
benchmarks. `full-stack-multicycle` is the two-cycle compilation gate; it
covers learning, utility carryover, and production compilation across cycles
without reset but omits click/visual in cycle 2. `full-stack-multicycle-full`
covers all nine trial types in both cycles with compilation disabled.
