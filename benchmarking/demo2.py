"""ACT-R unit 2 letter-recognition task scenario."""
from __future__ import annotations

import time
from typing import Any

LETTERS: tuple[str, ...] = (
    "B", "C", "D", "F", "G", "H", "J", "K", "L", "M", "N",
    "P", "Q", "R", "S", "T", "V", "W", "X", "Y", "Z",
)


class Demo2:
    def __init__(self) -> None:
        self.api: Any = None
        self.window: Any = None
        self.response: str | None = None

    def setup(self, api: Any, seed: tuple[int, int]) -> None:
        self.api = api
        api.set_system_parameter(":starting-parameters", [":seed", list(seed)])
        api.sgp(":v", False)
        api.add_command("demo2-key-press", self.respond)
        api.monitor_command("output-key", "demo2-key-press")

    def respond(self, _model: str, key: str) -> None:
        self.response = key
        self.api.clear_exp_window()

    def block(self, api: Any) -> list[dict[str, Any]]:
        letters = api.permute_list(list(LETTERS))
        count = 2 if getattr(api, "parity_mode", False) else len(letters)
        trials: list[dict[str, Any]] = []
        for letter in letters[:count]:
            started = time.perf_counter_ns()
            api.reset()
            reset_ns = time.perf_counter_ns() - started

            setup_started = time.perf_counter_ns()
            self.window = api.open_exp_window(
                "Letter recognition",
                visible=False,
            )
            api.add_text_to_exp_window(self.window, letter, x=125, y=150)
            api.install_device(self.window)
            self.response = None
            setup_ns = time.perf_counter_ns() - setup_started

            run_started = time.perf_counter_ns()
            api.run(10.0)
            run_ns = time.perf_counter_ns() - run_started
            trials.append(
                {
                    "reset_ns": reset_ns,
                    "setup_ns": setup_ns,
                    "run_ns": run_ns,
                    "model_time": float(api.model_time()),
                    "outcome": self.response,
                    "stimulus": letter,
                }
            )
        return trials
