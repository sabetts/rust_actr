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
- The mouse click trial is restored. Its callback adds a text item at click
  time; this masks the known conflict-event difference in issue 1 while still
  exercising mouse movement, clicking, and the button callback.

The oracle is the vendored `actr7.x` Lisp tree. Do not edit it. Do not commit a
new differential probe while it is failing; use it as a local reproducer until
the engine or model is fixed.

## Divergences and status

### 1. `:needs-mouse` and mouse click (current investigation)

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

Current status: `probe-mouse-click` is green and committed. The full-stack
click trial is also restored and trace-clean by having the button callback add
a text item to the window. The added visual update produces matching
`visicon-update`/conflict events in both engines and masks the base Lisp/Rust
conflict-event difference. The underlying engine gap is still open.

If Rust needs the parameter, the likely files are:

- `rust_actr7/src/engine/params.rs` — classify `:NEEDS-MOUSE` as supported.
- `rust_actr7/src/engine.rs` — add `needs_mouse` to `Config` and parse it.
- `rust_actr7/src/engine/debug.rs` — apply it at runtime if `Both`, and set the
  cursor at window install.

Regression check after an engine change:

```powershell
python benchmarking\parity_scenarios.py --workload real-bst-ppm
python benchmarking\verify_scenarios.py --workload real-bst-ppm
cargo test --manifest-path rust_actr7/Cargo.toml
```

`real-bst-ppm` also sets `:needs-mouse t`, so it is the canary for changing
cursor initialization.

**Integration status: restored with a model-side workaround.** The task puts
`click` first, builds a button-only display at block start, and the click
callback adds the later visual text target. The callback's visual update masks
the extra Lisp conflict, and `full-stack-battery` is trace-clean again. The
underlying event difference is still worth fixing so callbacks that do not
change the window do not need this trick.

Further isolation: the minimal probe reproduces the extra conflict even when
the button has no action and no task callback, so it is not the callback's
command. Adding `:ul t`, `:egs`, or `:show-focus t` does not remove it. The
extra line appears with the `MOUSE click-mouse` notification itself. Instrumenting
Lisp `schedule-event-now` shows the trigger is the command event:

```text
SCHEDULE-NOW "click-mouse" (:PARAMS (PROBE-MOUSE-CLICK (343 333 1080) INDEX)
                              :MAINTENANCE T :MODULE MOUSE)
```

The event is scheduled as maintenance, yet Lisp emits `CONFLICT-RESOLUTION`
immediately after it. A global Rust conflict fix broke `real-bst-ppm`, which
does not show the extra line in its normal trace, so the trigger is contextual,
not simply every click. A next step is to run the same schedule instrumentation
through `real-bst-ppm` and compare its click command event/queue state.

An attempted fix added a `CONFLICT-RESOLUTION` after every
`ZzMouseNotify` for `CLICK-MOUSE`. It did not match Lisp: `real-bst-ppm`
failed at trace line 94 (`VISION visicon-update` vs the added
`CONFLICT-RESOLUTION`). That attempt was reverted.

A second attempt added the conflict only when `!cr_armed`. It also failed:
full-stack still lacked the Lisp conflict at `0.863` (Rust kept only the later
`0.953` conflict). That attempt was reverted too. `cr_armed` alone is not the
discriminator.

The minimal probe and full-stack differ even though both use `:needs-mouse t`
and the same click productions. The probe?s Rust trace has the `0.933` conflict;
full-stack?s does not. That means the remaining difference is model-state or
event-queue context, not a simple unconditional mouse-notification rule.

Do not add another global click conflict. The battery keeps the text-adding
callback workaround until the state difference is identified.

Next step for this thread: inspect the Lisp `handle-simple-command-request` /
`notify-motor-device` path for `click-mouse` and compare the exact event stream
against `real-bst-ppm` (which also clicks with `:needs-mouse t`). The difference
may depend on model state, utility/reward, or whether the click is the first
manual action; identify that before changing Rust.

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

A true full-cycle target now exists as `full-stack-multicycle-full`
(experimental, not in the default parity gate). It runs all nine trials in both
cycles, installs the device and starts the hand once per block, and for each
cycle only clears the window and re-adds the button.

Current full-cycle state:

- `kind oval` on `click-find` removes the unattended oval/label selection
  ambiguity. Both engines now choose the same button location.
- The button is rebuilt at `x = 5 + 100 * cycle`; keeping the second click at a
  new location avoids a repeated-click/manual-state timing difference.
- All 18 trial outcomes and model times match.
- One trace-only difference remains after the compiled visual key at `8.622`:
  Lisp emits an extra `CONFLICT-RESOLUTION` at `8.872`, Rust at `8.772`.
  Everything after that re-converges.

The remaining difference looks like manual/mouse state carried across the
first click: the later `press-key` notification/conflict lands 100 ms earlier
in Rust. It is the same family as the extra click-notification conflict in
issue 1, not a visual feature/finst difference.

Do not put `full-stack-multicycle-full` in `DEFAULT_WORKLOADS` until that last
event is fixed. A focused next probe should keep one button, click twice with
a `press-key` between the clicks, and trace the manual finger state and
`CONFLICT-RESOLUTION` timings. The earlier `install-device`-every-cycle attempt
was invalid: it did not isolate the repeated-click/manual state.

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

1. `:needs-mouse` / mouse click probe and fix. **Done; battery workaround in place.**
2. Restore the full-stack mouse trial. **Done.**
3. Blending order and noise. **Resolved; probe added and battery uses `:blt t`.**
4. Clear-window / visicon ordering. **Resolved by clear + add without reinstall.**
5. Scheduled event output filtering. **Resolved; engine fix + probe.**
6. Production-compilation cycle accounting. **Compilation and reduced two-cycle parity green; visual second-cycle state remains open.**

## Verification after each change

```powershell
cargo fmt --manifest-path rust_actr7/Cargo.toml --check
cargo test --manifest-path rust_actr7/Cargo.toml
cargo build --manifest-path rust_actr7/Cargo.toml --release
python rust_actr7\fixtures\differential\run_cases.py --server both --isolate
python benchmarking\parity_scenarios.py
python benchmarking\verify_scenarios.py
python benchmarking\run.py --engine all --workload full-stack-battery --repeats 1 --warmup 0
```

Remember the differential runner uses the debug binary; benchmarking uses the
release binary. Rebuild the correct one after engine changes.
