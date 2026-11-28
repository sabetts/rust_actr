"""ACT-R unit 3 perceptual-motor issues task scenario."""
from __future__ import annotations

import time
from typing import Any

ALPHABET: tuple[str, ...] = tuple("abcdefghijklmnopqrstuvwxyz")


def _search(items: list[str], target: tuple[str, ...]) -> bool:
    if len(items) > len(target):
        return False
    for start in range(len(target) - len(items) + 1):
        if list(target[start : start + len(items)]) == items:
            return True
    return False


class PmIssues:
    def __init__(self) -> None:
        self.api: Any = None
        self.window: Any = None
        self.responses: list[str] = []
        self.response_time: float | None = None

    def setup(self, api: Any, seed: tuple[int, int]) -> None:
        self.api = api
        api.set_system_parameter(":starting-parameters", [":seed", list(seed)])
        api.sgp(":v", False)
        api.add_command("pm-issues-response", self.respond)
        api.monitor_command("output-key", "pm-issues-response")
        api.add_command("pm-issue-display", self.display_prompt)

    def respond(self, _model: str, key: str) -> None:
        if self.response_time is None:
            self.response_time = float(self.api.model_time())
        self.responses.insert(0, key)

    def display_prompt(self, prompt: str) -> None:
        prompt = prompt.lower()
        self.api.clear_exp_window(self.window)
        self.api.add_text_to_exp_window(self.window, prompt, x=125, y=150)

    def block(self, api: Any) -> list[dict[str, Any]]:
        parity = getattr(api, "parity_mode", False)
        count = 2 if parity else 26
        trials: list[dict[str, Any]] = []
        for index in range(count):
            trials.append(self.trial(api, index, parity))
        return trials

    def trial(self, api: Any, index: int, parity: bool) -> dict[str, Any]:
        started = time.perf_counter_ns()
        api.reset()
        reset_ns = time.perf_counter_ns() - started

        setup_started = time.perf_counter_ns()
        if parity:
            letter = ALPHABET[index]
            which = "next" if index == 0 else "previous"
            delay = 1500
        else:
            letter = api.permute_list(list(ALPHABET))[0]
            which = "next" if int(api.random(2)) == 0 else "previous"
            delay = 1500 + int(api.random(1000))
        self.window = api.open_exp_window("Simple task", visible=False)
        api.install_device(self.window)
        api.add_text_to_exp_window(self.window, letter, x=130, y=150)
        api.schedule_event_relative(
            delay,
            "pm-issue-display",
            params=[which.upper()],
            time_in_ms=True,
            output="medium",
        )
        self.responses = []
        self.response_time = None
        setup_ns = time.perf_counter_ns() - setup_started

        run_started = time.perf_counter_ns()
        api.run(10.0)
        run_ns = time.perf_counter_ns() - run_started
        correct = (
            len(self.responses) == 2
            and self.response_time is not None
            and self.response_time > delay
            and self.responses[-1].lower() == letter.lower()
            and (
                _search(list(reversed(self.responses)), ALPHABET)
                if which == "next"
                else _search(self.responses, ALPHABET)
            )
        )
        return {
            "reset_ns": reset_ns,
            "setup_ns": setup_ns,
            "run_ns": run_ns,
            "model_time": float(api.model_time()),
            "outcome": correct,
            "task": which,
            "letter": letter,
            "delay": delay,
            "responses": list(self.responses),
            "response_time": self.response_time,
        }
