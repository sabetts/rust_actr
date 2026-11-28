# Sperling Lisp/Rust trace parity

Status: complete. `real-sperling` is in the default byte-exact trace gate.

## Root cause

Lisp creates visicon features for window items only when the window is
installed. `init-exp-window` (`act-gui-interface.lisp:521`) sorts added
subviews with `subview-sort` (`x`, then `y`, then type), independent of window
visibility. Rust materialized each live item immediately, so Sperling's
row-major letter adds were numbered row-major instead of Lisp's column-major
order.

The auto-stuffed location was the same physical letter (`G`), but Lisp called
it `VISUAL-LOCATION1` and Rust called it `VISUAL-LOCATION4`; later visual
requests then bound different physical features.

## Fix

Implemented the Lisp create/add/install lifecycle for live RPC windows:

- `create-*` stores an item definition without display.
- `add-*` places the item in the window; pre-install adds wait for install.
- `install-device` materializes pre-install items in `subview-sort` order.
- Post-install adds materialize immediately in add order.
- Text, button, line, and image items are covered.
- Driver helpers retain their immediate installed-window behavior.

## Verification

```powershell
cargo test
python benchmarking\parity_scenarios.py
python benchmarking\verify_scenarios.py
python rust_actr7\fixtures\differential\run_cases.py --server both --isolate
```

`real-sperling` trace/model times match Lisp, and the strict
`probe-live-text-before-install` plus `probe-create-window-items` probes pass.
