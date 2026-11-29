"""ACT-R unit 5 one-hit blackjack task scenario (deterministic decks)."""
from __future__ import annotations

import time
from typing import Any

# (model's three cards, opponent's three cards).  The third card is the hit;
# fixed hands keep the benchmark and trace parity deterministic.
HANDS: tuple[tuple[tuple[int, int, int], tuple[int, int, int]], ...] = (
    ((10, 6, 5), (7, 10, 4)),
    ((9, 7, 5), (8, 6, 9)),
    ((8, 6, 7), (9, 5, 10)),
    ((10, 7, 4), (6, 10, 8)),
    ((7, 7, 7), (10, 5, 6)),
    ((10, 5, 6), (8, 10, 4)),
    ((9, 8, 5), (7, 9, 6)),
    ((8, 8, 6), (10, 4, 9)),
    ((10, 8, 3), (9, 10, 2)),
    ((7, 6, 10), (8, 8, 5)),
    ((9, 6, 9), (6, 10, 7)),
    ((10, 4, 9), (7, 7, 8)),
    ((8, 7, 6), (10, 6, 5)),
    ((6, 6, 10), (9, 6, 8)),
    ((10, 9, 2), (8, 7, 6)),
    ((7, 8, 9), (6, 9, 7)),
    ((9, 9, 3), (10, 5, 8)),
    ((8, 5, 10), (7, 10, 6)),
    ((10, 10, 2), (9, 4, 10)),
    ((6, 9, 10), (8, 8, 6)),
)


def score_cards(cards: list[int], bust: int = 21) -> int:
    total = sum(cards)
    for _ in range(cards.count(1)):
        if total + 10 <= bust:
            total += 10
    return total


def outcome(own: list[int], other: list[int], bust: int = 21) -> str:
    own_total = score_cards(own, bust)
    other_total = score_cards(other, bust)
    if own_total > bust:
        return "bust"
    if other_total > bust or own_total > other_total:
        return "win"
    return "lose"


class OneHit:
    def __init__(self) -> None:
        self.api: Any = None
        self.response: str | None = None

    def setup(self, api: Any, seed: tuple[int, int]) -> None:
        self.api = api
        api.set_system_parameter(":starting-parameters", [":seed", list(seed)])
        api.sgp(":v", False)
        api.add_command("1hit-bj-key-press", self.record_key)
        api.monitor_command("output-key", "1hit-bj-key-press")
        api.set_sim_hook(self.number_sims)

    def number_sims(self, left: Any, right: Any) -> float | bool:
        try:
            a = float(left)
            b = float(right)
        except (TypeError, ValueError):
            return False
        if b == 0:
            return False
        return -abs(a - b) / max(a, b)

    def record_key(self, _model: str, key: str) -> None:
        self.response = key

    def block(self, api: Any) -> list[dict[str, Any]]:
        started = time.perf_counter_ns()
        api.reset()
        reset_ns = time.perf_counter_ns() - started
        count = 1 if getattr(api, "parity_mode", False) else len(HANDS)
        trials: list[dict[str, Any]] = []
        for index, (model_cards, opponent_cards) in enumerate(HANDS[:count]):
            trials.append(self.hand(api, index, list(model_cards), list(opponent_cards)))
            trials[-1]["reset_ns"] = reset_ns if index == 0 else 0
        return trials

    def hand(
        self,
        api: Any,
        index: int,
        model_cards: list[int],
        opponent_cards: list[int],
    ) -> dict[str, Any]:
        setup_started = time.perf_counter_ns()
        self.response = None
        self.show_model_cards(api, model_cards[:2], opponent_cards[0])
        setup_ns = time.perf_counter_ns() - setup_started

        run_started = time.perf_counter_ns()
        api.run_full_time(10.0)
        model_choice = (self.response or "s").lower()
        if model_choice == "h":
            model_final = model_cards
        else:
            model_final = model_cards[:2]
        opponent_choice = "h" if score_cards(opponent_cards[:2]) < 15 else "s"
        if opponent_choice == "h":
            opponent_final = opponent_cards
        else:
            opponent_final = opponent_cards[:2]
        mres = outcome(model_final, opponent_final)
        ores = outcome(opponent_final, model_final)
        self.show_model_results(api, model_final, opponent_final, mres, ores)
        run_ns = time.perf_counter_ns() - run_started
        return {
            "reset_ns": 0,
            "setup_ns": setup_ns,
            "run_ns": run_ns,
            "model_time": float(api.model_time()),
            "outcome": mres,
            "response": model_choice,
            "hand": index + 1,
            "model_cards": model_final,
            "opponent_cards": opponent_final,
        }

    def show_model_cards(self, api: Any, cards: list[int], opponent_up: int) -> None:
        if api.buffer_read("goal"):
            api.mod_focus(
                "mc1", cards[0],
                "mc2", cards[1],
                "mc3", None,
                "mtot", None,
                "mstart", score_cards(cards),
                "mresult", None,
                "oc1", opponent_up,
                "oc2", None,
                "oc3", None,
                "otot", None,
                "ostart", score_cards([opponent_up]),
                "oresult", None,
                "state", "start",
            )
        else:
            api.goal_focus(
                [
                    "isa", "game-state",
                    "mc1", cards[0],
                    "mc2", cards[1],
                    "mstart", score_cards(cards),
                    "oc1", opponent_up,
                    "ostart", score_cards([opponent_up]),
                    "state", "start",
                ]
            )

    def show_model_results(
        self,
        api: Any,
        model_cards: list[int],
        opponent_cards: list[int],
        mres: str,
        ores: str,
    ) -> None:
        model_hit = model_cards[2] if len(model_cards) == 3 else None
        opponent_hit = opponent_cards[2] if len(opponent_cards) == 3 else None
        api.mod_focus(
            "mc1", model_cards[0],
            "mc2", model_cards[1],
            "mc3", model_hit,
            "mtot", score_cards(model_cards),
            "mstart", score_cards(model_cards[:2]),
            "mresult", mres,
            "oc1", opponent_cards[0],
            "oc2", opponent_cards[1],
            "oc3", opponent_hit,
            "otot", score_cards(opponent_cards),
            "ostart", score_cards(opponent_cards[:1]),
            "oresult", ores,
            "state", "results",
        )
        api.run_full_time(10.0)
