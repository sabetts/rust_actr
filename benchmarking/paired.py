"""ACT-R unit 4 paired-associate task scenario."""
from __future__ import annotations

import time
from typing import Any

PAIRS: tuple[tuple[str, str], ...] = (
    ("bank", "0"),
    ("card", "1"),
    ("dart", "2"),
    ("face", "3"),
    ("game", "4"),
    ("hand", "5"),
    ("jack", "6"),
    ("king", "7"),
    ("lamb", "8"),
    ("mask", "9"),
    ("neck", "0"),
    ("pipe", "1"),
    ("quip", "2"),
    ("rope", "3"),
    ("sock", "4"),
    ("tent", "5"),
    ("vent", "6"),
    ("wall", "7"),
    ("xray", "8"),
    ("zinc", "9"),
)


class Paired:
    def __init__(self) -> None:
        self.api: Any = None
        self.window: Any = None
        self.response: str | None = None

    def setup(self, api: Any, seed: tuple[int, int]) -> None:
        self.api = api
        api.set_system_parameter(":starting-parameters", [":seed", list(seed)])
        api.sgp(":v", False)
        api.add_command("paired-response", self.record_key)
        api.monitor_command("output-key", "paired-response")

    def record_key(self, _model: str, key: str) -> None:
        self.response = key

    def block(self, api: Any) -> list[dict[str, Any]]:
        started = time.perf_counter_ns()
        api.reset()
        reset_ns = time.perf_counter_ns() - started

        self.window = api.open_exp_window("Paired-Associate Experiment", visible=False)
        api.install_device(self.window)
        trials: list[dict[str, Any]] = []
        parity = getattr(api, "parity_mode", False)
        blocks = 1 if parity else 8
        pair_count = 2 if parity else len(PAIRS)
        for block in range(blocks):
            pairs = api.permute_list(list(PAIRS))[:pair_count]
            for index, pair in enumerate(pairs):
                prompt, associate = pair[0], pair[1]
                setup_started = time.perf_counter_ns()
                api.clear_exp_window(self.window)
                api.add_text_to_exp_window(self.window, prompt, x=150, y=150)
                self.response = None
                setup_ns = time.perf_counter_ns() - setup_started

                run_started = time.perf_counter_ns()
                api.run_full_time(5.0)
                model_time = float(api.model_time())
                api.clear_exp_window(self.window)
                api.add_text_to_exp_window(self.window, associate, x=150, y=150)
                api.run_full_time(5.0)
                run_ns = time.perf_counter_ns() - run_started

                trials.append(
                    {
                        "reset_ns": reset_ns if not trials else 0,
                        "setup_ns": setup_ns,
                        "run_ns": run_ns,
                        "model_time": model_time,
                        "outcome": self.response,
                        "problem": prompt,
                        "expected": associate,
                        "block": block + 1,
                        "index": index + 1,
                    }
                )
        return trials
