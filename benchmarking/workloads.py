#!/usr/bin/env python3
"""The workloads used by the benchmark runner.

Two kinds of workload:

* ``Workload`` — a hand-written model measured with a fixed event count
  (``production-loop``, ``dm-scan-2000``, …).  This isolates one kernel
  feature.
* ``ScenarioWorkload`` — a real model from the Lisp repo, driven through the
  same RPC command sequence a tutorial/test driver uses (``fan-no-pm``,
  ``semantic-dynamic``, …).  The scenario itself lives in ``scenarios.py``.

Both kinds replay identically over the ACT-R RPC protocol (Lisp or Rust
server) and in-process through ``rust_actr``.
"""
from __future__ import annotations

from dataclasses import dataclass, replace
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
MODELS = HERE / "models"


@dataclass(frozen=True)
class Workload:
    name: str
    model: str
    seed: tuple[int, int] = (100, 0)
    events: int | None = None
    seconds: float | None = None
    repeats: int = 3
    warmup: int = 1
    description: str = ""

    @property
    def kind(self) -> str:
        return "synthetic"

    def resolve_model(self) -> Path:
        return (MODELS / self.model).resolve()

    def scaled(self, scale: float) -> "Workload":
        if scale == 1.0:
            return self
        if self.events is not None:
            return replace(self, events=max(1, round(self.events * scale)))
        if self.seconds is not None:
            return replace(self, seconds=self.seconds * scale)
        return self


@dataclass(frozen=True)
class ScenarioWorkload:
    name: str
    model: str
    scenario: str
    seed: tuple[int, int] = (100, 0)
    repeats: int = 3
    warmup: int = 1
    helpers: tuple[str, ...] = ()
    description: str = ""

    @property
    def kind(self) -> str:
        return "scenario"

    def resolve_model(self) -> Path:
        return self._resolve(self.model)

    def resolve_helper(self, helper: str) -> Path:
        return self._resolve(helper)

    @staticmethod
    def _resolve(text: str) -> Path:
        path = Path(text)
        if path.is_absolute():
            return path
        if text.startswith(("actr7.x/", "benchmarking/", "rust_actr7/")):
            return (ROOT / path).resolve()
        return (MODELS / path).resolve()

    def scaled(self, scale: float) -> "ScenarioWorkload":
        if scale == 1.0:
            return self
        return replace(self, repeats=max(1, round(self.repeats * scale)))


WORKLOADS: tuple[Workload | ScenarioWorkload, ...] = (
    # ---------------------------------------------------------- synthetic
    Workload(
        name="production-loop",
        model="production-loop.lisp",
        events=200_000,
        repeats=5,
        description="two-production toggle; scheduler + matching",
    ),
    Workload(
        name="retrieval-loop",
        model="retrieval-loop.lisp",
        events=100_000,
        repeats=5,
        description="successful retrieval every cycle",
    ),
    Workload(
        name="dm-scan-200",
        model="generated/dm-scan-200.lisp",
        events=10_000,
        repeats=5,
        description="retrieve over a 200-chunk declarative memory",
    ),
    Workload(
        name="dm-scan-2000",
        model="generated/dm-scan-2000.lisp",
        events=4_000,
        repeats=3,
        description="retrieve over a 2,000-chunk declarative memory",
    ),
    Workload(
        name="partial-matching-2000",
        model="generated/partial-matching-2000.lisp",
        events=1_000,
        repeats=5,
        description="partial match against 2,000 chunks",
    ),
    # ------------------------------------------------------- real models
    ScenarioWorkload(
        name="real-fan-no-pm",
        model="actr7.x/tutorial/unit5/fan-no-pm-model.lisp",
        scenario="fan-no-pm",
        seed=(1, 0),
        repeats=3,
        description="36-trial fan retrieval experiment, no device",
    ),
    ScenarioWorkload(
        name="real-semantic",
        model="actr7.x/tutorial/unit1/semantic.lisp",
        scenario="semantic",
        seed=(100, 0),
        repeats=50,
        description="canary category queries over DM",
    ),
    ScenarioWorkload(
        name="real-semantic-dynamic",
        model="actr7.x/tutorial/unit8/semantic-dynamic-model.lisp",
        scenario="semantic-dynamic",
        seed=(100, 0),
        repeats=20,
        description="dynamic goal references + production compilation",
    ),
    ScenarioWorkload(
        name="real-dynamic-compilation",
        model="actr7.x/test-models/models/dynamic-production-compilation-tests.lisp",
        scenario="dynamic-compilation",
        seed=(100, 0),
        repeats=20,
        description="production compilation across buffer configurations",
    ),
    ScenarioWorkload(
        name="real-bst-ppm",
        model="actr7.x/tutorial/unit8/bst-ppm-model.lisp",
        scenario="bst-ppm",
        seed=(100, 0),
        repeats=3,
        helpers=("benchmarking/models/bst-ppm-helpers.lisp",),
        description="15-trial BST: vision, mouse, imaginal-action, PPM, utility",
    ),
    ScenarioWorkload(
        name="real-demo2",
        model="actr7.x/tutorial/unit2/demo2-model.lisp",
        scenario="demo2",
        seed=(123456, 0),
        repeats=3,
        description="letter recognition: visual search, keyboard, window callbacks",
    ),
    ScenarioWorkload(
        name="real-paired",
        model="actr7.x/tutorial/unit4/paired-model.lisp",
        scenario="paired",
        seed=(200, 4),
        repeats=1,
        warmup=0,
        description="full paired-associate experiment: 20 pairs x 8 blocks",
    ),
    ScenarioWorkload(
        name="real-sperling",
        model="actr7.x/tutorial/unit3/sperling-model.lisp",
        scenario="sperling",
        seed=(100, 0),
        repeats=3,
        description="visual array + tone partial report over four onsets",
    ),
    ScenarioWorkload(
        name="full-stack-battery",
        model="full-stack-model.lisp",
        scenario="full-stack",
        seed=(101, 0),
        repeats=3,
        warmup=0,
        helpers=("benchmarking/models/full-stack-helpers.lisp",),
        description="multi-modal battery: vision, mouse, audio, memory, partial matching, blending, utility, practice",
    ),
    ScenarioWorkload(
        name="full-stack-multicycle",
        model="full-stack-model.lisp",
        scenario="full-stack-multicycle",
        seed=(101, 0),
        repeats=1,
        warmup=0,
        helpers=("benchmarking/models/full-stack-helpers.lisp",),
        description="two-cycle full-stack battery without a model reset",
    ),
    ScenarioWorkload(
        name="full-stack-multicycle-full",
        model="full-stack-model.lisp",
        scenario="full-stack-multicycle-full",
        seed=(101, 0),
        repeats=1,
        warmup=0,
        helpers=("benchmarking/models/full-stack-helpers.lisp",),
        description="two-cycle full-stack battery including click/visual in both cycles",
    ),
    ScenarioWorkload(
        name="full-stack-multicycle-full-pct",
        model="full-stack-model.lisp",
        scenario="full-stack-multicycle-full-pct",
        seed=(101, 0),
        repeats=1,
        warmup=0,
        helpers=("benchmarking/models/full-stack-helpers.lisp",),
        description="full-cycle battery with production-compilation detail",
    ),
    ScenarioWorkload(
        name="real-onehit",
        model="actr7.x/tutorial/unit5/1hit-blackjack-model.lisp",
        scenario="onehit",
        seed=(100, 0),
        repeats=1,
        warmup=0,
        helpers=("benchmarking/models/onehit-helpers.lisp",),
        description="20 fixed one-hit blackjack hands: sim-hook, PM, utility",
    ),
    ScenarioWorkload(
        name="real-pm-issues",
        model="actr7.x/tutorial/unit3/perceptual-motor-issues-model.lisp",
        scenario="pm-issues",
        seed=(101, 0),
        repeats=3,
        description="scheduled prompt + keyboard response, full alphabet",
    ),
    ScenarioWorkload(
        name="real-categorize",
        model="actr7.x/tutorial/unit8/categorize-model.lisp",
        scenario="categorize",
        seed=(100, 0),
        repeats=1,
        warmup=0,
        helpers=("benchmarking/models/categorize-helpers.lisp",),
        description="14-stimulus categorization: PPM, sim-hook, dynamic imaginal",
    ),
    ScenarioWorkload(
        name="real-siegler",
        model="actr7.x/tutorial/unit5/siegler-model.lisp",
        scenario="siegler",
        seed=(100, 0),
        repeats=3,
        description="six addition trials: aural, vocal, retrieval, imaginal",
    ),
)


def by_name(name: str) -> Workload | ScenarioWorkload:
    for workload in WORKLOADS:
        if workload.name == name:
            return workload
    raise KeyError(f"unknown workload {name!r}; choose from {', '.join(w.name for w in WORKLOADS)}")


def select(names: list[str] | None, scale: float = 1.0) -> list[Workload | ScenarioWorkload]:
    if not names:
        return [w.scaled(scale) for w in WORKLOADS]
    return [by_name(name).scaled(scale) for name in names]


def scenarios(workloads: list[Workload | ScenarioWorkload]) -> list[ScenarioWorkload]:
    return [w for w in workloads if isinstance(w, ScenarioWorkload)]
