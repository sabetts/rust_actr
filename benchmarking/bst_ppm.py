"""Building Sticks Task scenario for the benchmark harness.

This mirrors ``actr7.x/tutorial/lisp/bst-ppm.lisp`` but drives the model
through the generic benchmark API so the same command sequence runs against
Lisp, Rust RPC, and the in-process Python session.  The task supplies the
virtual window, button actions, similarity hook, and imaginal-action helper;
the model remains the stock ``tutorial/unit8/bst-ppm-model.lisp``.
"""
from __future__ import annotations

import time
from typing import Any

# The tutorial's 15-trial experiment list.
EXP_STIMS: tuple[tuple[int, int, int, int], ...] = (
    (15, 250, 55, 125),
    (10, 155, 22, 101),
    (14, 200, 37, 112),
    (22, 200, 32, 114),
    (10, 243, 37, 159),
    (22, 175, 40, 73),
    (15, 250, 49, 137),
    (10, 179, 32, 105),
    (20, 213, 42, 104),
    (14, 237, 51, 116),
    (12, 149, 30, 72),
    (14, 237, 51, 121),
    (22, 200, 32, 114),
    (14, 200, 37, 112),
    (15, 250, 55, 125),
)


def _number(value: Any) -> float | None:
    if isinstance(value, (int, float)):
        return float(value)
    try:
        return float(str(value).strip("'\""))
    except (TypeError, ValueError):
        return None


class BstPpm:
    def __init__(self) -> None:
        self.api: Any = None
        self.window: Any = None
        self.target = 0
        self.current_stick = 0
        self.current_line: Any = None
        self.done = False
        self.choice: str | None = None

    # ---------------------------------------------------------------- setup
    def setup(self, api: Any, seed: tuple[int, int]) -> None:
        self.api = api
        api.set_system_parameter(":starting-parameters", [":seed", list(seed)])
        api.sgp(":v", False)
        api.add_command("bst-number-sims", self.number_sims)
        api.add_command("bst-ppm-button-pressed", self.button_pressed)
        api.add_command("bst-ppm-reset-button-pressed", self.reset_display)
        api.add_command("bst-compute-difference", self.compute_difference)
        # Native sessions can install the hook directly; RPC servers resolve
        # the model's ``:sim-hook`` string through the command above.
        api.set_sim_hook(self.number_sims)

    # ---------------------------------------------------------------- block
    def block(self, api: Any) -> list[dict[str, Any]]:
        started = time.perf_counter_ns()
        api.reset()
        reset_ns = time.perf_counter_ns() - started
        trials: list[dict[str, Any]] = []
        for index, stim in enumerate(EXP_STIMS):
            setup_started = time.perf_counter_ns()
            self.build_display(*stim)
            api.install_device(self.window)
            api.start_hand_at_mouse()
            setup_ns = time.perf_counter_ns() - setup_started

            run_started = time.perf_counter_ns()
            api.run(60.0)
            run_ns = time.perf_counter_ns() - run_started
            trials.append(
                {
                    "reset_ns": reset_ns if index == 0 else 0,
                    "setup_ns": setup_ns,
                    "run_ns": run_ns,
                    "model_time": float(api.model_time()),
                    "outcome": self.choice,
                    "done": self.done,
                }
            )
        return trials

    # -------------------------------------------------------------- display
    def build_display(self, a: int, b: int, c: int, goal: int) -> None:
        self.target = goal
        self.current_stick = 0
        self.done = False
        self.choice = None
        self.current_line = None
        self.window = self.api.open_exp_window(
            "Building Sticks Task",
            visible=False,
            width=600,
            height=400,
        )

        self.api.add_button_to_exp_window(
            self.window,
            text="A",
            x=5,
            y=23,
            action=["bst-ppm-button-pressed", a, "under"],
            height=24,
            width=40,
        )
        self.api.add_button_to_exp_window(
            self.window,
            text="B",
            x=5,
            y=48,
            action=["bst-ppm-button-pressed", b, "over"],
            height=24,
            width=40,
        )
        self.api.add_button_to_exp_window(
            self.window,
            text="C",
            x=5,
            y=73,
            action=["bst-ppm-button-pressed", c, "under"],
            height=24,
            width=40,
        )
        self.api.add_button_to_exp_window(
            self.window,
            text="Reset",
            x=5,
            y=123,
            action="bst-ppm-reset-button-pressed",
            height=24,
            width=65,
        )

        self.api.add_line_to_exp_window(self.window, [75, 35], [a + 75, 35], "black")
        self.api.add_line_to_exp_window(self.window, [75, 60], [b + 75, 60], "black")
        self.api.add_line_to_exp_window(self.window, [75, 85], [c + 75, 85], "black")
        self.api.add_line_to_exp_window(
            self.window, [75, 110], [goal + 75, 110], "green"
        )

    def update_current_line(self) -> None:
        if self.current_stick == self.target:
            self.done = True
            self.api.modify_line_for_exp_window(
                self.current_line,
                [75, 135],
                [self.target + 75, 135],
            )
            self.api.add_text_to_exp_window(self.window, "Done", x=180, y=200)
        elif self.current_stick == 0:
            if self.current_line is not None:
                self.api.remove_items_from_exp_window(
                    self.window, self.current_line
                )
                self.current_line = None
        elif self.current_line is not None:
            self.api.modify_line_for_exp_window(
                self.current_line,
                [75, 135],
                [self.current_stick + 75, 135],
            )
        else:
            self.current_line = self.api.add_line_to_exp_window(
                self.window,
                [75, 135],
                [self.current_stick + 75, 135],
                "blue",
            )

    # -------------------------------------------------------------- callbacks
    def button_pressed(self, length: Any, direction: str) -> None:
        if self.choice is None:
            self.choice = direction
        if self.done:
            return
        value = _number(length)
        if value is None:
            return
        if self.current_stick > self.target:
            self.current_stick -= int(value)
        else:
            self.current_stick += int(value)
        self.update_current_line()

    def reset_display(self) -> None:
        if self.done:
            return
        self.current_stick = 0
        self.update_current_line()

    def number_sims(self, a: Any, b: Any) -> float | bool:
        left = _number(a)
        right = _number(b)
        if left is None or right is None:
            return False
        return abs(left - right) / -300.0

    def compute_difference(self) -> Any:
        chunk = self.api.buffer_read("imaginal")
        new_chunk = self.api.copy_chunk(chunk)
        length = self.api.chunk_slot_value(chunk, "length")
        goal_length = self.api.chunk_slot_value(chunk, "goal-length")
        left = _number(length)
        right = _number(goal_length)
        if left is None or right is None:
            return None
        self.api.mod_chunk(new_chunk, "difference", abs(left - right))
        return new_chunk
