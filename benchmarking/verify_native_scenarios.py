#!/usr/bin/env python3
"""Verify lisp-native scenario work against the RPC and Rust-Python paths.

The native pair is ``lisp-native`` vs ``rust-python``.  Comparing
``lisp-native`` with ``lisp-rpc`` as well catches mistakes in the Lisp task
port before those numbers are used.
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
import lisp_native  # noqa: E402
import workloads as workload_mod  # noqa: E402
from workloads import ScenarioWorkload  # noqa: E402

SKIP = {"full-stack-multicycle-full-pct"}


def _normal(value: Any) -> Any:
    if isinstance(value, str):
        return value.strip().strip("'\"")
    if isinstance(value, float) and value.is_integer():
        return int(value)
    return value


def _rpc_record(engine: str, workload: ScenarioWorkload, timeout: float) -> dict[str, Any]:
    args = [
        "--engine",
        engine,
        "--workload",
        workload.name,
        "--repeats",
        "1",
        "--warmup",
        "0",
        "--overhead-calls",
        "0",
    ]
    if engine == "python":
        records, _meta, _log = harness.run_client(args, timeout=timeout)
    else:
        with harness.Server(engine, timeout=timeout):
            records, _meta, _log = harness.run_client(args, timeout=timeout)
    if len(records) != 1:
        raise RuntimeError(f"{engine}/{workload.name}: expected one record, got {len(records)}")
    return records[0]


def _native_record(workload: ScenarioWorkload, timeout: float) -> dict[str, Any]:
    return lisp_native.run_workload(
        workload,
        repeats=1,
        warmup=0,
        timeout=timeout,
    )


def _compare(name: str, left_name: str, left: dict[str, Any],
             right_name: str, right: dict[str, Any]) -> list[str]:
    problems: list[str] = []
    if left.get("trials") != right.get("trials"):
        problems.append(
            f"trial count: {left_name}={left.get('trials')} "
            f"{right_name}={right.get('trials')}"
        )
    a_trials = left.get("trial_details") or []
    b_trials = right.get("trial_details") or []
    for index in range(min(len(a_trials), len(b_trials))):
        a = a_trials[index]
        b = b_trials[index]
        a_time = round(float(a.get("model_time", 0.0)), 6)
        b_time = round(float(b.get("model_time", 0.0)), 6)
        if a_time != b_time:
            problems.append(
                f"trial {index + 1} model time: "
                f"{left_name}={a_time} {right_name}={b_time}"
            )
        a_out = _normal(a.get("outcome"))
        b_out = _normal(b.get("outcome"))
        if isinstance(a_out, (int, float)) and isinstance(b_out, (int, float)):
            outcome_equal = abs(float(a_out) - float(b_out)) <= 1e-6
        else:
            outcome_equal = a_out == b_out
        if not outcome_equal:
            problems.append(
                f"trial {index + 1} outcome: "
                f"{left_name}={a_out!r} {right_name}={b_out!r}"
            )
        if len(problems) >= 8:
            break
    return problems


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workload", action="append", default=[])
    parser.add_argument("--timeout", type=float, default=900.0)
    parser.add_argument("--no-lisp-rpc", action="store_true")
    args = parser.parse_args()

    gen_models.generate()
    selected = workload_mod.scenarios(workload_mod.select(args.workload))
    selected = [workload for workload in selected if workload.name not in SKIP]
    if not selected:
        print("no scenario workloads selected")
        return 1

    failed = False
    for workload in selected:
        try:
            native = _native_record(workload, args.timeout)
            python = _rpc_record("python", workload, args.timeout)
            lisp = None if args.no_lisp_rpc else _rpc_record("lisp", workload, args.timeout)
        except Exception as exc:
            print(f"VERIFY-FAIL {workload.name}: {exc}")
            failed = True
            continue

        problems = _compare(workload.name, "lisp-native", native, "rust-python", python)
        if lisp is not None:
            problems += _compare(
                workload.name, "lisp-native", native, "lisp-rpc", lisp
            )
        if problems:
            failed = True
            print(f"VERIFY-FAIL {workload.name}")
            for problem in problems:
                print(f"  {problem}")
            continue
        count = native.get("trials", 0)
        print(f"VERIFY-OK   {workload.name} ({count} trials)")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
