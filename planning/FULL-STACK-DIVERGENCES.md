# Full-stack divergence handoff

This file records the engine and model issues exposed by the project-authored
`full-stack-battery` workload. It is a handoff document for an agent continuing
the work.

Current related state:

- Battery model: `benchmarking/models/full-stack-model.lisp`
- Task runner: `benchmarking/full_stack.py`
- Manifest and current scope: `planning/FULL-STACK-MODEL.md`
- Commits: `cf61f44` scaffold, `7449bc0` expanded coverage, `fc47604` docs/gate
- `full-stack-battery` runs one cycle per block, with three repeated blocks by
  default. Parity and verification use one block.
- The battery is in the default `benchmarking/parity_scenarios.py` gate.
- The mouse click trial is restored and no longer needs a callback text
  workaround. The click-notification and manual-preparation differences are
  fixed in the engine.
- `full-stack-multicycle-full` is also in the default gate with compilation
  disabled; reduced `full-stack-multicycle` keeps compilation enabled.

The oracle is the vendored `actr7.x` Lisp tree. Do not edit it. Do not commit a
new differential probe while it is failing; use it as a local reproducer until
the engine or model is fixed.

## Divergences and status

### 1. `:needs-mouse` and mouse click (resolved)

**Observed.** A visual button click trial produced no task callback on either
side in the first full-stack version, and the Lisp/Rust click timing differed by
about 224 ms. The model did not set `:needs-mouse t`.

**Likely cause.** Lisp treats `:needs-mouse` as meaningful device setup:

- `actr7.x/modules/act-gui-interface.lisp:504` installs a mouse cursor and sets
  its position to the window origin when a window is installed.
- `actr7.x/other-files/mouse.lisp:554` then puts the right hand at that cursor.

Rust currently classifies the parameter as a cosmetic flag:

- `rust_actr7/src/engine/params.rs` maps
  `:SHOW-FOCUS | :SHOW-FINGERS | :NEEDS-MOUSE` to
  `Ignored("GUI/display flag only")`.
- `rust_actr7/src/engine.rs` initializes `zz_mouse_cursor` to `(28, 2)` and
  resets it there.
- `rust_actr7/src/engine/debug.rs` `install_window` does not initialize the
  mouse cursor from the window origin.

So the likely fix is both:

1. Set `:needs-mouse t` in the model.
2. If Rust still differs, make Rust honor `:needs-mouse` by setting
   `zz_mouse_cursor` and `zz_mouse_pos` to the window origin during
   `install_window`, matching the Lisp AGI.

**First experiment.** Add a focused differential probe
`probe-mouse-click` with:

- `(sgp :needs-mouse t :v nil :esc t :seed (100 0))`
- one button, visual attention, cursor movement, `click-mouse`
- a task callback that prints `CLICK <model-time>`
- a final `DONE <model-time>`

Run with the debug Rust binary:

```powershell
cargo build --manifest-path rust_actr7/Cargo.toml
python rust_actr7\fixtures\differential\run_cases.py --server both --isolate --case probe-mouse-click --verbose
```

Decision tree:

**Result (current).** `probe-mouse-click` passes with `:needs-mouse t`:
both engines print `CLICK b <same model time>` and finish at the same model
time. The callback and cursor setup were the original functional blockers.

However, integrating the click trial into `full-stack-battery` still fails the
model-trace gate. At high detail Lisp has one extra
`CONFLICT-RESOLUTION` immediately after the `MOUSE click-mouse` notification
(`0.863`), while Rust does not. The callback time itself matches (`0.953`).
This is a separate base-module notification/conflict event difference, not a
cursor or `:needs-mouse` failure.

**Resolved.** The extra Lisp line is the click notification waking an armed
conflict-resolution. Rust `ZzMouseNotify` now calls `changed()` for
`CLICK-MOUSE`/`HOLD-MOUSE`, so it emits the conflict at the same time and only
when a conflict is actually armed. `real-bst-ppm` and `probe-mouse-click`
remain green.

A second part of the same fix updates Rust's last-prepared manual movement on
a mouse click: `click-mouse` is a right-index punch
(`other-files/mouse.lisp:467`), so the next `press-key` must compare against
that punch rather than the previous key's peck state. Without it, the cycle-2
visual key prepared two fewer features and finished 100 ms early.

`probe-manual-mouse-key` now pins the combined behavior: click, key, click,
key, with a high-detail model trace. Its first run reproduced the missing
`CONFLICT-RESOLUTION` and the 100 ms key-preparation gap; it is green after the
engine change. The old callback-text workaround is no longer needed and has
been removed from the full-stack task.

### 2. Blending candidate and noise order (resolved: model `:mp` state)

**Observed initially.** With `:blt t`, Lisp and Rust appeared to match the same
chunks in different orders (`B3, B2, B1` vs `B1, B2, B3`). With activation noise
enabled the blended value diverged (`1.896` vs `2.103`), so it looked semantic.

Relevant code:

- `rust_actr7/src/engine/dm.rs` `start_blending` builds candidates from
  `dm_alist_order`, then reverses the matches.
- `planning/PORTING-NOTES.md` #96/#97 describe the Lisp `dm-chunks` order and
  `find-matching-chunks` reversal.
- `actr7.x/extras/blending/blending.lisp` builds `chunk-list` from
  `dm-chunks`, then calls `find-matching-chunks`.

Do not simply switch Rust to raw DM insertion order: that fixed the battery but
broke `blending-test-7`. The fix must reproduce the exact `dm-chunks` signature
group ordering.

Current workaround: `:blt nil`, activation noise disabled for the blend trial.
This loses the blending × noise interaction.

Next step: add `probe-blending-order` with three same-signature target chunks
and activation noise on; compare candidate order, noise draws, blended value,
and model time. Re-run `blending-test-7` and `probe-activation-combo`.

### 3. `clear-exp-window` / visicon ordering (resolved by task sequence)

**Observed initially.** Clearing and reusing the window between visual trials
produced Lisp `visicon-update` where Rust had already set a visual-location.
The original sequence also called `install-device` again after the clear.

`probe-window-rebuild` now clears a window with an attended feature, adds a new
text item, and requests a new visual location **without reinstalling the
device**. Lisp and Rust match. Reinstalling the same window after a clear also
produces a Lisp-only “device already installed” warning, so the task should not
reinstall after a clear.

The full-stack battery clears and rebuilds its display at each block boundary.
It installs the device after reset, then uses the cleared window for the first
trial.

No engine change is currently needed. If a future task needs a reinstall after
`clear-exp-window`, compare the Lisp warning/device path first.

### 4. Scheduled task-event output filtering (resolved)

**Observed.** Scheduling a command with `output=False`:

- Lisp omitted the scheduled action from the model trace.
- Rust emitted `NONE <action>`.

Rust ignored the scheduled command?s output option and also failed to wake the
same conflict event Lisp produces after the command.

**Fixed.** `schedule_event_cmd` now passes the output flag into
`Engine::schedule_command_rpc`; `Out::Never` suppresses the command trace.
`Event::Command` now carries `wake_conflict`, set for `output=False`, matching
Lisp?s extra `CONFLICT-RESOLUTION` after the command.

`probe-scheduled-output` pins the behavior. The full-stack deadline still uses
`run-full-time` as a simple deterministic choice; it could use a scheduled
command now.

Regression checks: `real-pm-issues`, `probe-scheduled-window`, and
`probe-scheduled-output`.

### 5. Production compilation across cycles

**Observed.** A second cycle fired a compiled production whose generated name
differed: Lisp `PRODUCTION2`, Rust `PRODUCTION3`. Rust therefore installed one
extra or differently ordered compiled production. This may be duplicate
accounting like `PORTING-NOTES.md` #347, or an extra production that changes
later utility/noise behavior.

We also saw cross-trial composition attempts such as
`CHOOSE-HIGH & PRACTICE-READ`, because ACT-R carries the previous production
across trial boundaries.

Current state: one cycle per block; repeated blocks are separate resets.

`probe-compilation-cycle` now runs a two-production chain repeatedly without a
reset. The simple chain compiles and fires identically with `:pct t` disabled;
the probe is in the differential corpus. It does not reproduce the full-stack
multi-cycle divergence, which first differs on visual feature numbering
(`VISUAL-LOCATION2` vs `VISUAL-LOCATION0`) during the second click trial.

`full-stack-multicycle` now exists as a separate two-cycle parity target. It
runs cycle 1 normally, then cycle 2 as the seven non-visual trials. Production
compilation remains enabled; Lisp and Rust traces match, and outcomes/model
times verify.

Engine checks added for the compilation mismatch:

- GOAL composition now requires matching `TASK` values in both LHSes.
- MANUAL request/LHS composition applies the `R-B-C1` query restriction.
- IMAGINAL request/LHS composition is rejected when the buffer is strict
  harvested.

These reduced Rust's cycle-one compiled set from 17 productions (many nonsense
cross-task compositions such as `AUDIO-SPEAK & MEMORY-START`) to the same five
Lisp produces: visual encode/key, audio name/speak, memory start/imaginal,
partial start/done, and practice read/key.

`full-stack-multicycle-full` is now the full-cycle parity target and is in the
default gate. It runs all nine trials in both cycles, installs the device and
starts the hand once per block, clears/re-adds the button each cycle, and uses
`kind oval` on `click-find` so both engines select the button oval rather than
the label text. The button moves by 100 px each cycle, which keeps repeated
clicks in a clean manual state.

The target runs with production compilation disabled. The stable
`full-stack-multicycle` target retains compilation and covers learning and
composition across cycles. When compilation is enabled on the full target, the
next difference is a compiled-production LHS read-order difference: Lisp reads
`QUERY-BUFFER RETRIEVAL` before `BUFFER-READ AURAL`, while Rust reads `AURAL`
first. Names, model times, and outcomes match. That ordering is separate from
the click/manual fix and remains open; it is why the full target disables
compilation.

Full-cycle verification:

- `full-stack-battery` is green.
- `full-stack-multicycle` is green with compilation enabled.
- `full-stack-multicycle-full` is green with compilation disabled.
- `probe-manual-mouse-key` is green.

## Not divergences

- `:hear-self` default caused speech output to mask the next digit sound. The
  battery sets `:hear-self nil`.
- `:mp 0` is non-nil in ACT-R and enables partial matching. Restore it with
  `nil`, not `0`.
- `:sim-hook` is global and leaked into declarative partial matching. Enable it
  only around the procedural-partial-matching decision trials.
- The one-cycle block is the stable baseline; multi-cycle is a separate
  parity target for issue 5.

## Recommended order

1. `:needs-mouse` / mouse click probe and fix. **Resolved; click wake and manual prep fixed.**
2. Restore the full-stack mouse trial. **Done; callback workaround removed.**
3. Blending order and noise. **Resolved; probe added and battery uses `:blt t`.**
4. Clear-window / visicon ordering. **Resolved by clear + add without reinstall.**
5. Scheduled event output filtering. **Resolved; engine fix + probe.**
6. Production-compilation cycle accounting. **Reduced two-cycle parity green; full target green with compilation disabled. Compiled LHS read order remains open.**

## Verification after each change

```powershell
cargo fmt --manifest-path rust_actr7/Cargo.toml --check
cargo test --manifest-path rust_actr7/Cargo.toml
cargo build --manifest-path rust_actr7/Cargo.toml --release
python rust_actr7\fixtures\differential\run_cases.py --server both --isolate
python benchmarking\parity_scenarios.py
python benchmarking\verify_scenarios.py
python benchmarking\parity_scenarios.py --workload full-stack-multicycle-full
python benchmarking\verify_scenarios.py --workload full-stack-multicycle-full
python benchmarking\run.py --engine all --workload full-stack-battery --repeats 1 --warmup 0
```

Remember the differential runner uses the debug binary; benchmarking uses the
release binary. Rebuild the correct one after engine changes.
