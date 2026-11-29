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
    ("click", {"target": "b"}),
    ("visual", {"target": "B"}),
    ("audio", {"digit": 3, "expected": "three"}),
    ("memory", {"cue": "bank", "expected": "a"}),
    ("partial", {"probe": 5, "expected": 4}),
    ("blend", {"expected": None}),
    ("decision", {"cue": 45, "expected": "a"}),
    ("decision", {"cue": 55, "expected": "b"}),
    ("practice", {"target": "x"}),
)

VISUAL_DEADLINE_MS = 2000


def _correct(kind: str, outcome: Any, expected: Any) -> bool:
    if outcome is None:
        return False
    if kind == "blend":
        return outcome is not None
    return str(outcome).lower() == str(expected).lower()


def _number(value: Any) -> int | float | None:
    if isinstance(value, (int, float)):
        return value
    try:
        number = float(str(value).strip("'\""))
    except (TypeError, ValueError):
        return None
    return int(number) if number.is_integer() else number


class FullStack:
    def __init__(
        self,
        cycles: int = 1,
        disable_compilation: bool = False,
        full_cycles: bool = False,
        pct: bool = False,
    ) -> None:
        self.api: Any = None
        self.cycles = cycles
        self.disable_compilation = disable_compilation
        self.full_cycles = full_cycles
        self.pct = pct
        self.window: Any = None
        self.response: Any = None
        self.response_time: float | None = None
        self.timed_out = False
        self.deadline_hit = False
        self.click_ready = False
        self.visual_ready = False
        self.device_installed = False
        self.block_index = 0

    # ---------------------------------------------------------------- setup
    def setup(self, api: Any, seed: tuple[int, int]) -> None:
        self.api = api
        api.set_system_parameter(":starting-parameters", [":seed", list(seed)])
        api.sgp(":v", False)
        if self.pct:
            api.sgp(":pct", True)
        if self.disable_compilation:
            api.sgp(":epl", False)
        api.add_command("full-stack-key", self.record_key)
        api.monitor_command("output-key", "full-stack-key")
        api.add_command("full-stack-speech", self.record_speech)
        api.monitor_command("output-speech", "full-stack-speech")
        api.add_command("full-stack-number-sims", self.number_sims)
        api.add_command("full-stack-click", self.record_visual)
        api.set_sim_hook(self.number_sims)

    # ------------------------------------------------------------ callbacks
    def record_key(self, _model: str, key: Any) -> None:
        self.response = str(key).lower()
        if self.response_time is None:
            self.response_time = float(self.api.model_time())

    def record_speech(self, _model: str, text: Any) -> None:
        self.response = text
        if self.response_time is None:
            self.response_time = float(self.api.model_time())

    def record_visual(self, target: Any) -> None:
        self.response = str(target).lower()
        if self.response_time is None:
            self.response_time = float(self.api.model_time())

    def number_sims(self, left: Any, right: Any) -> float | bool:
        try:
            a = float(left)
            b = float(right)
        except (TypeError, ValueError):
            return False
        return -abs(a - b) / 100.0

    # ---------------------------------------------------------------- block
    def block(self, api: Any) -> list[dict[str, Any]]:
        started = time.perf_counter_ns()
        api.reset()
        reset_ns = time.perf_counter_ns() - started

        if self.disable_compilation:
            api.sgp(":epl", False)
        if self.pct:
            api.sgp(":pct", True)

        if self.window is None:
            self.window = api.open_exp_window(
                "Full-stack battery", visible=False, width=400, height=300
            )
        self.block_index += 1
        self.device_installed = False
        trials: list[dict[str, Any]] = []
        for cycle in range(self.cycles):
            cycle_trials = CYCLE
            if cycle > 0 and not self.full_cycles:
                cycle_trials = tuple(
                    item for item in CYCLE if item[0] not in ("click", "visual")
                )
            else:
                api.clear_exp_window(self.window)
                self.click_ready = False
                self.visual_ready = False
                self.show_click(api, "b", cycle)
                self.click_ready = True
            for kind, spec in cycle_trials:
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
        if kind == "click":
            expected = spec["target"]
        elif kind == "visual":
            if not self.visual_ready:
                self.show_visual(api, spec["target"])
                self.visual_ready = True
            expected = spec["target"].lower()
            deadline_at = float(api.model_time()) + VISUAL_DEADLINE_MS
        elif kind == "audio":
            api.install_device(["speech", "microphone"])
            api.new_digit_sound(spec["digit"])
            expected = spec["expected"]
        elif kind == "partial":
            api.sgp(":mp", 0.5)
            expected = spec["expected"]
        elif kind == "blend":
            expected = spec["expected"]
        elif kind == "decision":
            api.sgp(":ppm", 20.0)
            api.sgp(":sim-hook", "full-stack-number-sims")
            api.install_device(self.window)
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
        if kind == "partial":
            outcome = _number(api.buffer_slot_value("goal", "result"))
            api.sgp(":mp", None)
        elif kind == "blend":
            outcome = _number(api.buffer_slot_value("goal", "result"))
        elif kind == "decision":
            api.sgp(":ppm", None)
            api.sgp(":sim-hook", None)
            correct = outcome is not None and str(outcome).lower() == str(expected).lower()
            api.trigger_reward(1 if correct else 0)
        if kind != "decision":
            api.trigger_reward(0)
        return {
            "reset_ns": 0,
            "setup_ns": setup_ns,
            "run_ns": run_ns,
            "model_time": end_time,
            "trial_time": end_time - start_time,
            "outcome": outcome,
            "expected": expected,
            "correct": _correct(kind, outcome, expected),
            "trial": kind,
            "cycle": cycle + 1,
            "block": self.block_index,
            "timed_out": self.timed_out,
            "deadline_hit": self.deadline_hit,
        }

    # -------------------------------------------------------------- helpers
    def goal(self, kind: str, spec: dict[str, Any]) -> list[Any]:
        if kind == "click":
            return [
                "isa", "battery-goal",
                "task", "click",
                "state", "start",
                "target", spec["target"],
            ]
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
        if kind == "partial":
            return [
                "isa", "battery-goal",
                "task", "partial",
                "state", "start",
                "target", spec["probe"],
            ]
        if kind == "blend":
            return ["isa", "battery-goal", "task", "blend", "state", "start"]
        if kind == "decision":
            return [
                "isa", "battery-goal",
                "task", "decision",
                "state", "start",
                "cue", spec["cue"],
            ]
        return [
            "isa", "battery-goal",
            "task", "practice",
            "state", "start",
            "target", spec["target"],
        ]

    def show_click(self, api: Any, target: str, cycle: int = 0) -> None:
        api.add_button_to_exp_window(
            self.window,
            text=target.upper(),
            x=5 + 100 * cycle,
            y=23,
            action=["full-stack-click", target],
            width=40,
            height=24,
        )
        if not self.device_installed:
            api.install_device(self.window)
            self.device_installed = True
            api.start_hand_at_mouse()

    def show_visual(self, api: Any, target: str) -> None:
        api.add_text_to_exp_window(self.window, target.upper(), x=50, y=80)
