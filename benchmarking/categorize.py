"""ACT-R unit 8 categorization task scenario."""
from __future__ import annotations

import time
from typing import Any

STIMS: tuple[tuple[float, float, float, float], ...] = (
    (-1.025, 0.493, 0.048, -0.666),
    (-0.172, -0.557, 0.337, 0.163),
    (-0.98, 0.275, -0.005, -0.067),
    (-0.951, 0.259, 0.399, 0.093),
    (-0.96, 0.198, 0.38, 0.527),
    (0.665, -0.441, -0.508, -0.396),
    (-0.059, 0.243, -0.602, 0.624),
    (0.586, -0.511, 0.381, -0.507),
    (0.823, -0.539, 0.332, 0.633),
    (0.823, -0.504, -0.487, 0.776),
    (-1.114, -0.52, 0.636, -0.028),
    (-0.154, -0.562, -0.043, 0.057),
    (-0.856, 0.197, 0.241, 0.007),
    (0.704, -0.287, -0.164, 0.178),
)
SLOTS: tuple[str, ...] = ("eh", "es", "nl", "mh")


class Categorize:
    def __init__(self) -> None:
        self.api: Any = None

    def setup(self, api: Any, seed: tuple[int, int]) -> None:
        self.api = api
        api.set_system_parameter(":starting-parameters", [":seed", list(seed)])
        api.sgp(":v", False)

    def block(self, api: Any) -> list[dict[str, Any]]:
        count = 2 if getattr(api, "parity_mode", False) else len(STIMS)
        return [self.trial(api, stim) for stim in STIMS[:count]]

    def trial(self, api: Any, stim: tuple[float, ...]) -> dict[str, Any]:
        parity = getattr(api, "parity_mode", False)
        started = time.perf_counter_ns()
        api.reset()
        reset_ns = time.perf_counter_ns() - started

        setup_started = time.perf_counter_ns()
        pairs = list(zip(SLOTS, stim))
        if not parity:
            pairs = api.permute_list([list(pair) for pair in pairs])
        for slot, value in pairs:
            api.goal_focus(
                ["isa", "goal", "state", "add-attribute", "name", slot, "value", value]
            )
            api.run(20.0)
        api.goal_focus(["isa", "goal", "state", "categorize"])
        setup_ns = time.perf_counter_ns() - setup_started

        run_started = time.perf_counter_ns()
        api.run(20.0)
        run_ns = time.perf_counter_ns() - run_started
        chunk = api.buffer_read("imaginal")
        answer = api.chunk_slot_value(chunk, "category") if chunk else None
        if not isinstance(answer, (int, float)):
            outcome = None
        else:
            outcome = int(answer)
        return {
            "reset_ns": reset_ns,
            "setup_ns": setup_ns,
            "run_ns": run_ns,
            "model_time": float(api.model_time()),
            "outcome": outcome,
            "stimulus": list(stim),
        }
