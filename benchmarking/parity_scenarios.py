#!/usr/bin/env python3
"""Compare model traces for real-model benchmark scenarios in Lisp and Rust.

Each scenario runs one block through the benchmark client with tracing enabled,
using the same seed and command sequence.  The model-trace streams must match
line for line; model time and outcomes must match too.

    python benchmarking/parity_scenarios.py
    python benchmarking/parity_scenarios.py --workload real-bst-ppm
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import gen_models  # noqa: E402
import harness  # noqa: E402
import workloads as workload_mod  # noqa: E402

ENGINES = ("lisp", "rust")
# Scenarios currently clean enough for a byte-exact model trace.  The other
# real-model scenarios still have known trace formatting differences (warning
# placement and wrapped composition messages); pass --workload to inspect one.
DEFAULT_WORKLOADS = (
    "full-stack-battery",
    "full-stack-multicycle",
    "full-stack-multicycle-full",
    "full-stack-multicycle-full-pct",
    "real-bst-ppm",
    "real-categorize",
    "real-demo2",
    "real-onehit",
    "real-paired",
    "real-pm-issues",
    "real-siegler",
    "real-sperling",
)


def run_scenario(engine: str, name: str, timeout: float) -> dict[str, Any]:
    args = [
        "--engine",
        engine,
        "--workload",
        name,
        "--repeats",
        "1",
        "--warmup",
        "0",
        "--overhead-calls",
        "0",
        "--parity",
        "--trace",
    ]
    with harness.Server(engine, timeout=timeout):
        records, _meta, _log = harness.run_client(args, timeout=timeout)
    if len(records) != 1:
        raise RuntimeError(f"{engine}/{name}: expected one record, got {len(records)}")
    return records[0]


def trace_lines(record: dict[str, Any]) -> list[str]:
    return [
        line.rstrip()
        for line in record.get("trace") or []
        if line.strip()
    ]


def compare(name: str, lisp: dict[str, Any], rust: dict[str, Any]) -> list[str]:
    problems: list[str] = []
    left = trace_lines(lisp)
    right = trace_lines(rust)
    if left != right:
        for index in range(max(len(left), len(right))):
            a = left[index] if index < len(left) else "<missing>"
            b = right[index] if index < len(right) else "<missing>"
            if a != b:
                problems.append(f"trace line {index + 1}: lisp={a!r} rust={b!r}")
                break
        else:
            problems.append(f"trace length: lisp={len(left)} rust={len(right)}")
    lisp_trials = lisp.get("trial_details") or []
    rust_trials = rust.get("trial_details") or []
    if len(lisp_trials) != len(rust_trials):
        problems.append(
            f"trial count: lisp={len(lisp_trials)} rust={len(rust_trials)}"
        )
    for index in range(min(len(lisp_trials), len(rust_trials))):
        a = lisp_trials[index]
        b = rust_trials[index]
        if round(float(a.get("model_time", 0.0)), 6) != round(
            float(b.get("model_time", 0.0)), 6
        ):
            problems.append(
                f"trial {index + 1} model time: "
                f"lisp={a.get('model_time')} rust={b.get('model_time')}"
            )
        if a.get("outcome") != b.get("outcome"):
            problems.append(
                f"trial {index + 1} outcome: "
                f"lisp={a.get('outcome')!r} rust={b.get('outcome')!r}"
            )
        if len(problems) >= 8:
            break
    return problems


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workload", action="append", default=[])
    parser.add_argument("--timeout", type=float, default=900.0)
    args = parser.parse_args()

    gen_models.generate()
    names = args.workload or list(DEFAULT_WORKLOADS)
    selected = workload_mod.select(names)
    scenarios = workload_mod.scenarios(selected)
    if not scenarios:
        print("no scenario workloads selected")
        return 1

    failed = False
    for workload in scenarios:
        try:
            results = {
                engine: run_scenario(engine, workload.name, args.timeout)
                for engine in ENGINES
            }
        except Exception as exc:
            print(f"PARITY-FAIL {workload.name}: {exc}")
            failed = True
            continue
        problems = compare(workload.name, results["lisp"], results["rust"])
        if problems:
            failed = True
            print(f"PARITY-FAIL {workload.name}")
            for problem in problems:
                print(f"  {problem}")
            continue
        lines = len(trace_lines(results["lisp"]))
        print(
            f"PARITY-OK   {workload.name} "
            f"({lines} trace lines, {results['lisp'].get('trials', 0)} trials)"
        )
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
