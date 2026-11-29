#!/usr/bin/env python3
"""Run scenario workloads in a direct SBCL process (the lisp-native engine).

Unlike ``lisp-rpc`` this does not start a dispatcher or connect a socket.  The
model and the task driver execute in one SBCL process, and the Lisp task code
records the phase timings itself.
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
ACTR = ROOT / "actr7.x"
NATIVE = HERE / "native"
CLEAR = HERE / "models" / "generated" / "clear-user-models.lisp"

sys.path.insert(0, str(HERE))

import gen_models  # noqa: E402
import harness  # noqa: E402
import workloads as workload_mod  # noqa: E402
from workloads import ScenarioWorkload  # noqa: E402


# scenario -> (lisp file, setup function, block function, config)
NATIVE_SCENARIOS: dict[str, tuple[str, str, str, Any]] = {
    "fan-no-pm": ("fan-no-pm.lisp", "bench-fan-setup", "bench-fan-block", None),
    "semantic": ("semantic.lisp", "bench-semantic-setup", "bench-semantic-block", None),
    "semantic-dynamic": (
        "semantic-dynamic.lisp",
        "bench-semantic-dynamic-setup",
        "bench-semantic-dynamic-block",
        None,
    ),
    "dynamic-compilation": (
        "dynamic-compilation.lisp",
        "bench-dynamic-compilation-setup",
        "bench-dynamic-compilation-block",
        None,
    ),
    "bst-ppm": ("bst-ppm.lisp", "bench-bst-setup", "bench-bst-block", None),
    "categorize": (
        "categorize.lisp",
        "bench-categorize-setup",
        "bench-categorize-block",
        None,
    ),
    "demo2": ("demo2.lisp", "bench-demo2-setup", "bench-demo2-block", None),
    "onehit": ("onehit.lisp", "bench-onehit-setup", "bench-onehit-block", None),
    "paired": ("paired.lisp", "bench-paired-setup", "bench-paired-block", None),
    "pm-issues": ("pm-issues.lisp", "bench-pm-setup", "bench-pm-block", None),
    "siegler": ("siegler.lisp", "bench-siegler-setup", "bench-siegler-block", None),
    "sperling": (
        "sperling.lisp",
        "bench-sperling-setup",
        "bench-sperling-block",
        None,
    ),
    "full-stack": (
        "full-stack.lisp",
        "bench-full-stack-setup",
        "bench-full-stack-block",
        {"cycles": 1, "full-cycles": False},
    ),
    "full-stack-multicycle": (
        "full-stack.lisp",
        "bench-full-stack-setup",
        "bench-full-stack-block",
        {"cycles": 2, "full-cycles": False},
    ),
    "full-stack-multicycle-full": (
        "full-stack.lisp",
        "bench-full-stack-setup",
        "bench-full-stack-block",
        {"cycles": 2, "full-cycles": True},
    ),
}


def _lisp_path(path: Path) -> str:
    return str(path.resolve()).replace("\\", "\\\\").replace('"', '\\"')


def _load_form(path: Path) -> str:
    return f'(load "{_lisp_path(path)}")'


def _config_expr(config: Any) -> str:
    if config is None:
        return "nil"
    if isinstance(config, bool):
        return "t" if config else "nil"
    if isinstance(config, (int, float)):
        return str(config)
    if isinstance(config, str):
        escaped = config.replace("\\", "\\\\").replace('"', '\\"')
        return f'"{escaped}"'
    if isinstance(config, dict):
        parts = ["list"]
        for key, value in config.items():
            parts.append(f":{key}")
            parts.append(_config_expr(value))
        return "(" + " ".join(parts) + ")"
    if isinstance(config, (list, tuple)):
        return "(list " + " ".join(_config_expr(item) for item in config) + ")"
    raise TypeError(f"unsupported native config value {config!r}")


def _script(workload: ScenarioWorkload, repeats: int, warmup: int, parity: bool) -> str:
    try:
        native_file, setup, block, config = NATIVE_SCENARIOS[workload.scenario]
    except KeyError as exc:
        raise RuntimeError(
            f"no lisp-native task driver for scenario {workload.scenario!r}"
        ) from exc

    if parity:
        raise RuntimeError("lisp-native does not support parity mode yet")

    helpers = [workload.resolve_helper(helper) for helper in workload.helpers]
    model = workload.resolve_model()
    lines = [
        f'(load "{_lisp_path(NATIVE / "common.lisp")}")',
        "(defvar *dont-start-dispatcher* t)",
        "(let ((bench-load-start (bench-now-ns)))",
        f"  {_load_form(ACTR / 'load-act-r.lisp')}",
        f"  {_load_form(CLEAR)}",
    ]
    for helper in helpers:
        lines.append(f"  {_load_form(helper)}")
    lines.extend(
        [
            f"  {_load_form(model)}",
            f"  {_load_form(NATIVE / native_file)}",
            "  (setf *bench-load-ns* (bench-elapsed-ns bench-load-start)))",
            "(actr-bench-run",
            f'  :workload "{workload.name}"',
            f'  :scenario "{workload.scenario}"',
            f'  :model "{_lisp_path(model)}"',
            f"  :seed '({workload.seed[0]} {workload.seed[1]})",
            f"  :repeats {repeats}",
            f"  :warmup {warmup}",
            "  :load-ns *bench-load-ns*",
            f"  :setup '{setup}",
            f"  :block '{block}",
            f"  :config {_config_expr(config)})",
        ]
    )
    return "\n".join(lines) + "\n"


def run_workload(
    workload: ScenarioWorkload,
    repeats: int,
    warmup: int,
    timeout: float,
    cpu: int | None = None,
) -> dict[str, Any]:
    gen_models.generate()
    with tempfile.TemporaryDirectory() as tmp:
        script = Path(tmp) / "run.lisp"
        script.write_text(_script(workload, repeats, warmup, False), encoding="utf-8")
        command = [
            "sbcl",
            "--noinform",
            "--non-interactive",
            "--load",
            str(script),
        ]
        if cpu is not None and sys.platform.startswith("linux"):
            command = ["taskset", "-c", str(cpu), *command]
        proc = subprocess.run(
            command,
            cwd=ACTR,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
    if proc.returncode != 0:
        raise RuntimeError(
            f"lisp-native {workload.name} failed\n"
            f"stdout:\n{proc.stdout}\nstderr:\n{proc.stderr}"
        )

    records = []
    for line in proc.stdout.splitlines():
        if line.startswith("BENCH_JSON "):
            records.append(json.loads(line[len("BENCH_JSON ") :]))
    if len(records) != 1:
        raise RuntimeError(
            f"lisp-native {workload.name}: expected one BENCH_JSON record, "
            f"got {len(records)}\nstdout:\n{proc.stdout}\nstderr:\n{proc.stderr}"
        )
    record = records[0]
    record["engine"] = "lisp-native"
    record["workload"] = workload.name
    return record


def run_engine(
    selected: list[Any],
    args: argparse.Namespace,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    scenarios = [
        workload
        for workload in selected
        if isinstance(workload, ScenarioWorkload)
        and workload.name != "full-stack-multicycle-full-pct"
    ]
    if not scenarios:
        return [], {
            "engine": "lisp-native",
            "backend": "native",
            "overhead_median_ns": None,
            "log": "",
        }

    records: list[dict[str, Any]] = []
    logs: list[str] = []
    for workload in scenarios:
        repeats = args.repeats if args.repeats is not None else workload.repeats
        warmup = args.warmup if args.warmup is not None else workload.warmup
        record = run_workload(
            workload,
            repeats=repeats,
            warmup=warmup,
            timeout=args.timeout,
            cpu=args.pin_cpu,
        )
        records.append(record)
        logs.append(f"lisp-native {workload.name}: {record.get('median_ns', 0)} ns")
    return records, {
        "engine": "lisp-native",
        "backend": "native",
        "overhead_median_ns": None,
        "log": "\n".join(logs),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workload", action="append", default=[])
    parser.add_argument("--repeats", type=int, default=None)
    parser.add_argument("--warmup", type=int, default=None)
    parser.add_argument("--timeout", type=float, default=900.0)
    parser.add_argument("--pin-cpu", type=int, default=None)
    args = parser.parse_args()

    selected = workload_mod.select(args.workload)
    records, meta = run_engine(selected, args)
    for record in records:
        print(json.dumps(record))
    print(json.dumps(meta))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
