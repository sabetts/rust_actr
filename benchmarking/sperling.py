"""ACT-R unit 3 Sperling partial-report task scenario."""
from __future__ import annotations

import time
from typing import Any

LETTERS: tuple[str, ...] = (
    "B", "C", "D", "F", "G", "H", "J", "K", "L", "M", "N",
    "P", "Q", "R", "S", "T", "V", "W", "X", "Y", "Z",
)
ONSETS: tuple[float, ...] = (0.0, 0.15, 0.30, 1.0)


class Sperling:
    def __init__(self) -> None:
        self.api: Any = None
        self.window: Any = None
        self.responses: list[str] = []

    def setup(self, api: Any, seed: tuple[int, int]) -> None:
        self.api = api
        api.set_system_parameter(":starting-parameters", [":seed", list(seed)])
        api.sgp(":v", False)
        api.add_command("sperling-response", self.record_key)
        api.monitor_command("output-key", "sperling-response")

    def record_key(self, _model: str, key: str) -> None:
        if key.lower() != "space":
            self.responses.append(key)

    def block(self, api: Any) -> list[dict[str, Any]]:
        if getattr(api, "parity_mode", False):
            onsets = list(ONSETS[:2])
        else:
            onsets = api.permute_list(list(ONSETS))
        return [self.trial(api, onset) for onset in onsets]

    def trial(self, api: Any, onset: float) -> dict[str, Any]:
        parity = getattr(api, "parity_mode", False)
        started = time.perf_counter_ns()
        api.reset()
        reset_ns = time.perf_counter_ns() - started

        setup_started = time.perf_counter_ns()
        letters = list(LETTERS) if parity else api.permute_list(list(LETTERS))
        row = 1 if parity else int(api.random(3))
        answers: list[str] = []
        self.window = api.open_exp_window("Sperling Experiment", visible=False)
        for i in range(3):
            for j in range(4):
                text = letters[j + i * 4]
                if i == row:
                    answers.append(text)
                api.add_text_to_exp_window(
                    self.window,
                    text,
                    x=75 + j * 50,
                    y=100 + i * 50,
                )
        api.install_device(self.window)
        freq = (2000, 1000, 500)[row]
        api.new_tone_sound(freq, 0.5, onset)
        clear_delay = 1000 if parity else 900 + int(api.random(200))
        api.schedule_event_relative(
            clear_delay,
            "clear-exp-window",
            params=[self.window],
            time_in_ms=True,
        )
        self.responses = []
        setup_ns = time.perf_counter_ns() - setup_started

        run_started = time.perf_counter_ns()
        api.run(30.0)
        run_ns = time.perf_counter_ns() - run_started
        score = sum(1 for answer in answers if any(answer.lower() == r.lower() for r in self.responses))
        return {
            "reset_ns": reset_ns,
            "setup_ns": setup_ns,
            "run_ns": run_ns,
            "model_time": float(api.model_time()),
            "outcome": score,
            "onset": onset,
            "row": row,
            "answers": answers,
            "responses": list(self.responses),
        }
