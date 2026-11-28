"""Full-stack ACT-R battery scenario for the benchmark harness.

The model is ``models/full-stack-model.lisp``.  This task owns the window,
sounds, trial sequencing, deadlines, responses, and (later) rewards.  A block
resets once and then runs several trial types without resetting, so utility
learning and production compilation can persist across trials.
"""
from __future__ import annotations

import time
from typing import Any

CYCLE: tuple[tuple[str, dict[str, Any]], ...] = (
    ("visual", {"target": "B"}),
    ("audio", {"digit": 3, "expected": "three"}),
    ("memory", {"cue": "bank", "expected": "a"}),
    ("practice", {"target": "x"}),
)

VISUAL_DEADLINE_MS = 2000


class FullStack:
    def __init__(self) -> None:
        self.api: Any = None
        self.window: Any = None
        self.response: Any = None
        self.response_time: float | None = None
        self.timed_out = False
        self.deadline_hit = False

    # ---------------------------------------------------------------- setup
    def setup(self, api: Any, seed: tuple[int, int]) -> None:
        self.api = api
        api.set_system_parameter(":starting-parameters", [":seed", list(seed)])
        api.sgp(":v", False)
        api.add_command("full-stack-key", self.record_key)
        api.monitor_command("output-key", "full-stack-key")
        api.add_command("full-stack-speech", self.record_speech)
        api.monitor_command("output-speech", "full-stack-speech")

    # ------------------------------------------------------------ callbacks
    def record_key(self, _model: str, key: Any) -> None:
        self.response = str(key).lower()
        if self.response_time is None:
            self.response_time = float(self.api.model_time())

    def record_speech(self, _model: str, text: Any) -> None:
        self.response = text
        if self.response_time is None:
            self.response_time = float(self.api.model_time())

    # ---------------------------------------------------------------- block
    def block(self, api: Any) -> list[dict[str, Any]]:
        started = time.perf_counter_ns()
        api.reset()
        reset_ns = time.perf_counter_ns() - started

        if self.window is None:
            self.window = api.open_exp_window(
                "Full-stack battery", visible=False, width=400, height=300
            )

        cycles = 1 if getattr(api, "parity_mode", False) else 4
        trials: list[dict[str, Any]] = []
        for cycle in range(cycles):
            for kind, spec in CYCLE:
                trial = self.trial(api, kind, spec, cycle)
                trial["reset_ns"] = reset_ns if not trials else 0
                trials.append(trial)
        return trials

    # ---------------------------------------------------------------- trial
    def trial(
        self,
        api: Any,
        kind: str,
        spec: dict[str, Any],
        cycle: int,
    ) -> dict[str, Any]:
        self.response = None
        self.response_time = None
        self.timed_out = False
        self.deadline_hit = False

        setup_started = time.perf_counter_ns()
        deadline_at = 0.0
        if kind == "visual":
            api.clear_exp_window(self.window)
            self.show_visual(api, spec["target"])
            expected = spec["target"].lower()
            deadline_at = float(api.model_time()) + VISUAL_DEADLINE_MS
        elif kind == "audio":
            api.install_device(["speech", "microphone"])
            api.new_digit_sound(spec["digit"])
            expected = spec["expected"]
        else:
            api.install_device(self.window)
            expected = spec["expected"] if kind == "memory" else spec["target"]

        api.goal_focus(self.goal(kind, spec))
        setup_ns = time.perf_counter_ns() - setup_started

        start_time = float(api.model_time())
        run_started = time.perf_counter_ns()
        if kind == "visual":
            api.run_full_time(VISUAL_DEADLINE_MS / 1000.0)
        else:
            api.run(5.0)
        run_ns = time.perf_counter_ns() - run_started
        end_time = float(api.model_time())

        if kind == "visual":
            self.deadline_hit = end_time >= deadline_at
            self.timed_out = self.response is None or (
                self.response_time is not None and self.response_time >= deadline_at
            )
        outcome = self.response
        return {
            "reset_ns": 0,
            "setup_ns": setup_ns,
            "run_ns": run_ns,
            "model_time": end_time,
            "trial_time": end_time - start_time,
            "outcome": outcome,
            "expected": expected,
            "correct": outcome is not None and str(outcome) == str(expected),
            "trial": kind,
            "cycle": cycle + 1,
            "timed_out": self.timed_out,
            "deadline_hit": self.deadline_hit,
        }

    # -------------------------------------------------------------- helpers
    def goal(self, kind: str, spec: dict[str, Any]) -> list[Any]:
        if kind == "visual":
            return [
                "isa", "battery-goal",
                "task", "visual",
                "state", "start",
                "target", spec["target"],
            ]
        if kind == "audio":
            return ["isa", "battery-goal", "task", "audio", "state", "start"]
        if kind == "memory":
            return [
                "isa", "battery-goal",
                "task", "memory",
                "state", "start",
                "cue", spec["cue"],
            ]
        return [
            "isa", "battery-goal",
            "task", "practice",
            "state", "start",
            "target", spec["target"],
        ]

    def show_visual(self, api: Any, target: str) -> None:
        api.add_text_to_exp_window(self.window, target.upper(), x=50, y=80)
        api.install_device(self.window)
