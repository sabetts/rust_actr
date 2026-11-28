"""Siegler addition task scenario for the benchmark harness.

The model hears two digits and speaks the sum.  This mirrors
``actr7.x/tutorial/lisp/siegler.lisp``: an aural input, declarative retrieval
of the addends and answer, imaginal accumulation, and a vocal response.
"""
from __future__ import annotations

import time
from typing import Any

PROBLEMS: tuple[tuple[int, int], ...] = ((1, 1), (1, 2), (1, 3), (2, 2), (2, 3), (3, 3))


class Siegler:
    def __init__(self) -> None:
        self.api: Any = None
        self.response: str | None = None

    def setup(self, api: Any, seed: tuple[int, int]) -> None:
        self.api = api
        api.set_system_parameter(":starting-parameters", [":seed", list(seed)])
        api.sgp(":v", False)
        api.add_command("siegler-response", self.record_speech)
        api.monitor_command("output-speech", "siegler-response")

    def record_speech(self, _model: str, string: str) -> None:
        self.response = string

    def block(self, api: Any) -> list[dict[str, Any]]:
        return [self.trial(api, first, second) for first, second in PROBLEMS]

    def trial(self, api: Any, first: int, second: int) -> dict[str, Any]:
        started = time.perf_counter_ns()
        api.reset()
        reset_ns = time.perf_counter_ns() - started

        setup_started = time.perf_counter_ns()
        api.install_device(["speech", "microphone"])
        self.response = None
        api.new_digit_sound(first)
        api.new_digit_sound(second, onset=0.75)
        setup_ns = time.perf_counter_ns() - setup_started

        run_started = time.perf_counter_ns()
        api.run(30.0)
        run_ns = time.perf_counter_ns() - run_started
        return {
            "reset_ns": reset_ns,
            "setup_ns": setup_ns,
            "run_ns": run_ns,
            "model_time": float(api.model_time()),
            "outcome": self.response,
            "problem": f"{first}+{second}",
        }
