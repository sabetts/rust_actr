#!/usr/bin/env python3
"""Run benchmark workloads and print machine-readable results.

The same script drives:

* ``--engine lisp`` / ``--engine rust``: an already-running ACT-R RPC server,
  through the stock ``actr7.x/tutorial/python/actr.py`` client.
* ``--engine python``: the in-process ``rust_actr`` native session.

Results are emitted as one ``BENCH_JSON {...}`` line per workload, plus a
final ``BENCH_META {...}`` line.  ``run.py`` starts the servers and collects
these lines.
"""
from __future__ import annotations

import argparse
import json
import statistics
import sys
import time
import traceback
from pathlib import Path
from typing import Any, Callable


def _unquote(value: Any) -> Any:
    if isinstance(value, str) and len(value) >= 2 and value[0] == value[-1]:
        if value[0] in ("'", '"'):
            return value[1:-1]
    return value


def _action_result_text(value: Any) -> str | None:
    if value is None:
        return None
    if isinstance(value, str):
        return value
    if isinstance(value, (list, tuple)):
        return "(" + " ".join(str(item) for item in value) + ")"
    return str(value)

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
TUTORIAL_PYTHON = ROOT / "actr7.x" / "tutorial" / "python"
CLEAR_MODELS = HERE / "models" / "generated" / "clear-user-models.lisp"

sys.path.insert(0, str(HERE))
from scenarios import SCENARIOS  # noqa: E402
from workloads import ScenarioWorkload, Workload, select  # noqa: E402


class RpcApi:
    """The stock Python ACT-R client, talking to a server."""

    backend = "rpc"

    def __init__(self) -> None:
        sys.path.insert(0, str(TUTORIAL_PYTHON))
        import actr  # type: ignore

        self.actr = actr
        self.trace_lines: list[str] | None = None
        self.trace_enabled = False
        if actr.current_connection is None:
            raise RuntimeError("could not connect to an ACT-R RPC server")
        # The client enables trace monitors on connect.  Turn them off before
        # loading anything: the benchmark cares about engine time, not output.
        try:
            actr.stop_output()
        except Exception:
            pass

    def _check(self, value: Any, what: str) -> Any:
        if value is False:
            raise RuntimeError(f"{what} failed")
        return value

    def reset_models(self) -> None:
        # ACT-R auto-loads user-loads/*.lisp, and the Lisp server has no remote
        # clear-all command.  This sidecar deletes every auto-loaded model (and
        # any prior benchmark model) with `(delete-model ...)`, which both
        # servers understand.
        self._check(
            self.actr.load_act_r_code(str(CLEAR_MODELS)),
            "clear benchmark models",
        )

    def load(self, path: Path, seed: tuple[int, int]) -> None:
        self._check(self.actr.load_act_r_model(str(path)), f"load {path}")

    def load_all(self, paths: list[Path], seed: tuple[int, int]) -> None:
        for path in paths[:-1]:
            self._check(self.actr.load_act_r_code(str(path)), f"load code {path}")
        self.load(paths[-1], seed)

    def set_trace(self, enabled: bool) -> None:
        # `:v` is the model-trace switch in both engines.
        self.trace_enabled = enabled
        self.actr.set_parameter_value(":v", enabled)

    def start_trace(self) -> None:
        self.trace_lines = []
        self._check(
            self.actr.add_command(
                "bench-trace-sink",
                self._trace_line,
                "Benchmark model-trace sink",
            ),
            "add trace sink",
        )
        self._check(
            self.actr.monitor_command("model-trace", "bench-trace-sink"),
            "monitor model-trace",
        )
        self.set_trace(True)

    def _trace_line(self, line: str) -> None:
        if self.trace_lines is not None:
            self.trace_lines.append(line)

    def take_trace(self) -> list[str]:
        lines = list(self.trace_lines or [])
        self.trace_lines = None
        self.set_trace(False)
        return lines

    def sgp(self, key: str, value: Any) -> None:
        self._check(self.actr.set_parameter_value(key, value), f"sgp {key}")

    def set_system_parameter(self, key: str, value: Any) -> None:
        self._check(
            self.actr.set_system_parameter_value(key, value),
            f"set-system-parameter {key}",
        )

    def mod_focus(self, *pairs: Any) -> None:
        self._check(self.actr.mod_focus(*pairs), "mod-focus")

    def goal_focus(self, name: str) -> None:
        self._check(self.actr.goal_focus(name), "goal-focus")

    def pdisable(self, *names: str) -> None:
        self._check(self.actr.pdisable(*names), "pdisable")

    def penable(self, *names: str) -> None:
        self._check(self.actr.penable(*names), "penable")

    def spp(self, *args: Any) -> None:
        self._check(self.actr.spp(*args), "spp")

    def buffer_slot_value(self, buffer: str, slot: str) -> Any:
        return self.actr.buffer_slot_value(buffer, slot)

    def buffer_read(self, buffer: str) -> Any:
        return self.actr.buffer_read(buffer)

    def chunk_slot_value(self, chunk: str, slot: str) -> Any:
        return self.actr.chunk_slot_value(chunk, slot)

    def copy_chunk(self, chunk: str) -> Any:
        return self.actr.copy_chunk(chunk)

    def mod_chunk(self, chunk: str, *mods: Any) -> Any:
        return self.actr.mod_chunk(chunk, *mods)

    def add_command(self, name: str, function: Callable[..., Any]) -> None:
        self._check(self.actr.add_command(name, function), f"add-command {name}")

    def monitor_command(self, original: str, monitor: str) -> None:
        self._check(
            self.actr.monitor_command(original, monitor),
            f"monitor-command {original} {monitor}",
        )

    def remove_command_monitor(self, original: str, monitor: str) -> None:
        self.actr.remove_command_monitor(original, monitor)

    def set_sim_hook(self, function: Callable[..., Any]) -> None:
        # The RPC server resolves the model's ``:sim-hook`` string through the
        # command registered by ``add_command``; there is no separate hook.
        pass

    def set_ppm_hook(self, function: Callable[..., Any]) -> None:
        pass

    def trigger_reward(self, value: Any, maintenance: bool = False) -> None:
        self._check(
            self.actr.trigger_reward(value, maintenance),
            "trigger-reward",
        )

    def open_exp_window(
        self,
        title: str,
        visible: bool = False,
        width: int = 300,
        height: int = 300,
        x: int = 300,
        y: int = 300,
    ) -> Any:
        return self._check(
            self.actr.open_exp_window(
                title,
                visible=visible,
                width=width,
                height=height,
                x=x,
                y=y,
            ),
            f"open-exp-window {title}",
        )

    def clear_exp_window(self, window: Any = None) -> Any:
        return self.actr.clear_exp_window(window)

    def add_text_to_exp_window(
        self,
        window: Any,
        text: str,
        x: int = 0,
        y: int = 0,
        color: str = "black",
        height: int = 20,
        width: int = 75,
        font_size: int = 12,
    ) -> Any:
        return self.actr.add_text_to_exp_window(
            window,
            text,
            x=x,
            y=y,
            color=color,
            height=height,
            width=width,
            font_size=font_size,
        )

    def add_line_to_exp_window(
        self,
        window: Any,
        start: Any,
        end: Any,
        color: Any = False,
    ) -> Any:
        return self.actr.add_line_to_exp_window(window, start, end, color)

    def add_button_to_exp_window(
        self,
        window: Any,
        text: str = "",
        x: int = 0,
        y: int = 0,
        action: Any = None,
        height: int = 20,
        width: int = 75,
        color: str = "gray",
    ) -> Any:
        return self.actr.add_button_to_exp_window(
            window,
            text=text,
            x=x,
            y=y,
            action=action,
            height=height,
            width=width,
            color=color,
        )

    def modify_line_for_exp_window(
        self,
        line: Any,
        start: Any,
        end: Any,
        color: Any = False,
    ) -> Any:
        return self.actr.modify_line_for_exp_window(line, start, end, color)

    def remove_items_from_exp_window(self, window: Any, *items: Any) -> Any:
        return self.actr.remove_items_from_exp_window(window, *items)

    def install_device(self, device: Any) -> None:
        self._check(self.actr.install_device(device), "install-device")

    def start_hand_at_mouse(self) -> None:
        self.actr.start_hand_at_mouse()

    def new_tone_sound(self, *args: Any, **kwargs: Any) -> Any:
        return self.actr.new_tone_sound(*args, **kwargs)

    def new_word_sound(self, *args: Any, **kwargs: Any) -> Any:
        return self.actr.new_word_sound(*args, **kwargs)

    def new_digit_sound(self, *args: Any, **kwargs: Any) -> Any:
        return self.actr.new_digit_sound(*args, **kwargs)

    def reset(self) -> None:
        self.actr.reset()
        if self.trace_enabled:
            self.actr.set_parameter_value(":v", True)

    def run_n_events(self, count: int) -> None:
        self._check(self.actr.run_n_events(count), "run-n-events")

    def run(self, seconds: float) -> None:
        self._check(self.actr.run(seconds), "run")

    def run_full_time(self, seconds: float) -> None:
        self._check(self.actr.run_full_time(seconds), "run-full-time")

    def permute_list(self, items: list[Any]) -> list[Any]:
        result = self.actr.permute_list(items)
        return result if isinstance(result, list) else []

    def random(self, limit: Any) -> Any:
        return self.actr.random(limit)

    def schedule_event_relative(
        self,
        delay: Any,
        action: str,
        params: Any = None,
        time_in_ms: bool = False,
        output: Any = True,
    ) -> None:
        self._check(
            self.actr.schedule_event_relative(
                delay,
                action,
                params=params,
                time_in_ms=time_in_ms,
                output=output,
            ),
            f"schedule-event-relative {action}",
        )

    def model_time(self) -> float:
        return float(self.actr.get_time())

    def ping(self) -> None:
        self.actr.get_time()

    def close(self) -> None:
        # `actr.stop()` assumes a socket-backed interface and fails after the
        # client switches to pipes, which both servers support.  Let the
        # process exit close the connection instead.
        pass


class LocalApi:
    """The in-process native session behind ``rust_actr``."""

    backend = "native"

    def __init__(self) -> None:
        try:
            from rust_actr import _native  # type: ignore
        except Exception as exc:  # pragma: no cover - import environment
            raise RuntimeError(
                "rust_actr is not importable; build/install it with maturin "
                "(see rust_actr7/python/README.md)"
            ) from exc
        self._native = _native
        self.session = None
        self.commands: dict[str, Callable[..., Any]] = {}
        self.monitors: dict[str, list[str]] = {}
        self.trace_lines: list[str] | None = None
        self.trace_enabled = False

    def _eval(self, name: str, *args: Any) -> list[Any]:
        if self.session is None:
            raise RuntimeError("no model loaded")
        raw = self.session.evaluate(name, json.dumps(list(args)))
        # The session accumulates trace even when it is not requested; discard
        # it so a long benchmark does not pay for unbounded trace storage.
        text = self.session.take_trace()
        if self.trace_lines is not None and text:
            self.trace_lines.extend(
                line.rstrip() for line in text.splitlines() if line.strip()
            )
        return json.loads(raw)

    def reset_models(self) -> None:
        # A fresh Session is created for every load.
        self.session = None
        self.commands.clear()
        self.monitors.clear()

    def load(self, path: Path, seed: tuple[int, int]) -> None:
        self.load_all([path], seed)

    def load_all(self, paths: list[Path], seed: tuple[int, int]) -> None:
        source = "\n".join(path.read_text(encoding="utf-8") for path in paths)
        self.session = self._native.Session(source, seed[0], seed[1])
        self.session.take_trace()

    def set_trace(self, enabled: bool) -> None:
        self.trace_enabled = enabled
        self._eval("sgp", ":v", enabled)

    def start_trace(self) -> None:
        self.trace_lines = []
        self.set_trace(True)

    def take_trace(self) -> list[str]:
        lines = list(self.trace_lines or [])
        self.trace_lines = None
        self.set_trace(False)
        return lines

    def sgp(self, key: str, value: Any) -> None:
        self._eval("set-parameter-value", key, value)

    def set_system_parameter(self, key: str, value: Any) -> None:
        self._eval("set-system-parameter-value", key, value)

    def mod_focus(self, *pairs: Any) -> None:
        self._eval("mod-focus", *pairs)

    def goal_focus(self, name: str) -> None:
        self._eval("goal-focus", name)

    def pdisable(self, *names: str) -> None:
        self._eval("pdisable", *names)

    def penable(self, *names: str) -> None:
        self._eval("penable", *names)

    def spp(self, *args: Any) -> None:
        self._eval("spp", *args)

    def buffer_slot_value(self, buffer: str, slot: str) -> Any:
        result = self._eval("buffer-slot-value", buffer, slot)
        return result[0] if result else None

    def buffer_read(self, buffer: str) -> Any:
        result = self._eval("buffer-read", buffer)
        return result[0] if result else None

    def chunk_slot_value(self, chunk: str, slot: str) -> Any:
        result = self._eval("chunk-slot-value", chunk, slot)
        value = result[0] if result else None
        if value is None:
            value = self.buffer_slot_value(chunk, slot)
        value = _unquote(value)
        if isinstance(value, str):
            try:
                number = float(value)
            except ValueError:
                return value
            return int(number) if number.is_integer() else number
        return value

    def copy_chunk(self, chunk: str) -> Any:
        result = self._eval("copy-chunk", chunk)
        return result[0] if result else None

    def mod_chunk(self, chunk: str, *mods: Any) -> Any:
        result = self._eval("mod-chunk", chunk, list(mods))
        return result[0] if result else None

    def add_command(self, name: str, function: Callable[..., Any]) -> None:
        self.commands[name.upper()] = function
        self._eval("add-act-r-command", name)

    def monitor_command(self, original: str, monitor: str) -> None:
        monitors = self.monitors.setdefault(original.upper(), [])
        if monitor.upper() not in monitors:
            monitors.append(monitor.upper())
            if self.session is not None:
                self.session.add_monitor(original, monitor)

    def remove_command_monitor(self, original: str, monitor: str) -> None:
        key = original.upper()
        self.monitors[key] = [
            name for name in self.monitors.get(key, []) if name != monitor.upper()
        ]
        if self.session is not None:
            self.session.remove_monitor(original, monitor)

    def set_sim_hook(self, function: Callable[..., Any]) -> None:
        if self.session is not None:
            self.session.set_sim_hook(function)

    def set_ppm_hook(self, function: Callable[..., Any]) -> None:
        if self.session is not None:
            self.session.set_ppm_hook(function)

    def trigger_reward(self, value: Any, maintenance: bool = False) -> None:
        self._eval("trigger-reward", value, maintenance)

    def open_exp_window(
        self,
        title: str,
        visible: bool = False,
        width: int = 300,
        height: int = 300,
        x: int = 300,
        y: int = 300,
    ) -> Any:
        result = self._eval(
            "open-exp-window",
            title,
            [
                ["visible", visible],
                ["width", width],
                ["height", height],
                ["x", x],
                ["y", y],
            ],
        )
        return result[0] if result else None

    def clear_exp_window(self, window: Any = None) -> Any:
        result = self._eval("clear-exp-window", window)
        return result[0] if result else None

    def add_text_to_exp_window(
        self,
        window: Any,
        text: str,
        x: int = 0,
        y: int = 0,
        color: str = "black",
        height: int = 20,
        width: int = 75,
        font_size: int = 12,
    ) -> Any:
        result = self._eval(
            "add-text-to-exp-window",
            window,
            text,
            [
                ["x", x],
                ["y", y],
                ["color", color],
                ["height", height],
                ["width", width],
                ["font-size", font_size],
            ],
        )
        return result[0] if result else None

    def add_line_to_exp_window(
        self,
        window: Any,
        start: Any,
        end: Any,
        color: Any = False,
    ) -> Any:
        args: list[Any] = [window, start, end]
        if color:
            args.append(color)
        result = self._eval("add-line-to-exp-window", *args)
        return result[0] if result else None

    def add_button_to_exp_window(
        self,
        window: Any,
        text: str = "",
        x: int = 0,
        y: int = 0,
        action: Any = None,
        height: int = 20,
        width: int = 75,
        color: str = "gray",
    ) -> Any:
        options: list[list[Any]] = [
            ["text", text],
            ["x", x],
            ["y", y],
            ["height", height],
            ["width", width],
            ["color", color],
        ]
        if action is not None:
            options.append(["action", action])
        result = self._eval("add-button-to-exp-window", window, options)
        return result[0] if result else None

    def modify_line_for_exp_window(
        self,
        line: Any,
        start: Any,
        end: Any,
        color: Any = False,
    ) -> Any:
        args: list[Any] = [line, start, end]
        if color:
            args.append(color)
        result = self._eval("modify-line-for-exp-window", *args)
        return result[0] if result else None

    def remove_items_from_exp_window(self, window: Any, *items: Any) -> Any:
        result = self._eval("remove-items-from-exp-window", window, *items)
        return result[0] if result else None

    def install_device(self, device: Any) -> None:
        self._eval("install-device", device)

    def start_hand_at_mouse(self) -> None:
        self._eval("start-hand-at-mouse")

    def new_tone_sound(self, *args: Any, **kwargs: Any) -> Any:
        return self._sound("new-tone-sound", args, kwargs)

    def new_word_sound(self, *args: Any, **kwargs: Any) -> Any:
        return self._sound("new-word-sound", args, kwargs)

    def new_digit_sound(self, *args: Any, **kwargs: Any) -> Any:
        return self._sound("new-digit-sound", args, kwargs)

    def _sound(self, name: str, args: Any, kwargs: dict[str, Any]) -> Any:
        params = list(args)
        if "onset" in kwargs:
            params.append(kwargs["onset"])
        if "location" in kwargs:
            params.append(kwargs["location"])
        if "time_in_ms" in kwargs:
            params.append(kwargs["time_in_ms"])
        result = self._eval(name, *params)
        return result[0] if result else None

    def _dispatch_fired(self) -> bool:
        if self.session is None:
            return False
        handled = False
        for command, _model, key in self.session.take_fired_commands():
            for monitor in self.monitors.get(command.upper(), []):
                function = self.commands.get(monitor)
                if function is not None:
                    function(_model, key)
                    handled = True
        for command, args in self.session.take_fired_task_commands():
            function = self.commands.get(command.upper())
            if function is not None:
                function(*args)
                handled = True
            for monitor in self.monitors.get(command.upper(), []):
                monitor_fn = self.commands.get(monitor)
                if monitor_fn is not None:
                    monitor_fn(*args)
                    handled = True
        return handled

    def _dispatch_device_actions(self) -> bool:
        if self.session is None:
            return False
        handled = False
        for command, args_json in self.session.take_pending_device_actions():
            function = self.commands.get(command.upper())
            if function is not None:
                function(*json.loads(args_json))
                handled = True
        return handled

    def _complete_host_action(self) -> bool:
        if self.session is None:
            return False
        pending = self.session.take_pending_host_action()
        if pending is None:
            return False
        name, args, simple = pending
        function = self.commands.get(name.upper())
        result = None
        if function is not None:
            try:
                result = function(*args)
            except Exception:
                result = None
        self.session.complete_host_action(_action_result_text(result), simple)
        return True

    def reset(self) -> None:
        self._eval("reset")
        if self.trace_enabled:
            self._eval("sgp", ":v", True)

    def run_n_events(self, count: int) -> None:
        self._eval("run-n-events", count)

    def run(self, seconds: float) -> None:
        if not (self.commands or self.monitors):
            self._eval("run", seconds)
            return
        self._run_stepped("run", seconds)

    def run_full_time(self, seconds: float) -> None:
        if not (self.commands or self.monitors):
            self._eval("run-full-time", seconds)
            return
        self._run_stepped("run-full-time", seconds)

    def permute_list(self, items: list[Any]) -> list[Any]:
        result = self._eval("permute-list", items)
        return result[0] if result and isinstance(result[0], list) else []

    def random(self, limit: Any) -> Any:
        result = self._eval("act-r-random", limit)
        return result[0] if result else None

    def schedule_event_relative(
        self,
        delay: Any,
        action: str,
        params: Any = None,
        time_in_ms: bool = False,
        output: Any = True,
    ) -> None:
        options = [
            ["params", list(params or [])],
            ["module", ":NONE"],
            ["priority", 0],
            ["maintenance", False],
            ["destination", None],
            ["details", None],
            ["output", output],
            ["time-in-ms", time_in_ms],
            ["precondition", None],
        ]
        self._eval("schedule-event-relative", delay, action, options)

    def _run_stepped(self, name: str, value: Any) -> None:
        if self.session is None:
            raise RuntimeError("no model loaded")
        limit, full, should_run = self.session.run_begin(name, value)
        if not should_run:
            return
        while True:
            more = self.session.run_chunk(limit, full, 1, None)
            self.session.take_trace()
            handled = self._complete_host_action()
            handled = self._dispatch_device_actions() or handled
            handled = self._dispatch_fired() or handled
            if not more and not handled:
                break

    def model_time(self) -> float:
        return float(self._eval("get-time", True)[0])

    def ping(self) -> None:
        self._eval("get-time", True)

    def close(self) -> None:
        self.session = None


def _measure(api: Any, workload: Workload, count: int | None) -> int:
    if count is not None:
        api.run_n_events(count)
    elif workload.seconds is not None:
        api.run(workload.seconds)
    else:  # pragma: no cover - registry invariant
        raise RuntimeError(f"{workload.name} has no measured operation")
    return time.perf_counter_ns()


def _model_display(path: Path) -> str:
    try:
        return str(path.relative_to(ROOT))
    except ValueError:
        return str(path)


def _median(values: list[int]) -> int:
    return int(statistics.median(values)) if values else 0


def run_synthetic(api: Any, workload: Workload, repeats: int, warmup: int) -> dict[str, Any]:
    count = workload.events
    path = workload.resolve_model()
    if not path.is_file():
        raise FileNotFoundError(
            f"missing benchmark model {path}; run `python gen_models.py`"
        )

    api.reset_models()
    t0 = time.perf_counter_ns()
    api.load(path, workload.seed)
    load_ns = time.perf_counter_ns() - t0

    api.set_trace(False)

    for _ in range(warmup):
        api.reset()
        _measure(api, workload, count)

    times: list[int] = []
    resets: list[int] = []
    model_times: list[float] = []
    for _ in range(repeats):
        r0 = time.perf_counter_ns()
        api.reset()
        resets.append(time.perf_counter_ns() - r0)
        t0 = time.perf_counter_ns()
        _measure(api, workload, count)
        times.append(time.perf_counter_ns() - t0)
        model_times.append(api.model_time())

    return {
        "kind": "synthetic",
        "workload": workload.name,
        "model": _model_display(path),
        "events": count,
        "seconds": workload.seconds,
        "repeats": repeats,
        "warmup": warmup,
        "load_ns": load_ns,
        "reset_ns": resets,
        "times_ns": times,
        "model_times": model_times,
        "median_ns": _median(times),
        "min_ns": int(min(times)),
        "max_ns": int(max(times)),
        "mean_ns": int(statistics.fmean(times)),
    }


def run_scenario(
    api: Any,
    workload: ScenarioWorkload,
    repeats: int,
    warmup: int,
    trace: bool = False,
    parity: bool = False,
) -> dict[str, Any]:
    scenario = SCENARIOS[workload.scenario]
    path = workload.resolve_model()
    if not path.is_file():
        raise FileNotFoundError(f"missing benchmark model {path}")
    helpers = [workload.resolve_helper(helper) for helper in workload.helpers]
    for helper in helpers:
        if not helper.is_file():
            raise FileNotFoundError(f"missing benchmark helper {helper}")

    api.reset_models()
    t0 = time.perf_counter_ns()
    api.load_all([*helpers, path], workload.seed)
    load_ns = time.perf_counter_ns() - t0

    api.set_trace(False)
    api.parity_mode = parity
    scenario.setup(api, workload.seed)

    for _ in range(warmup):
        scenario.block(api)

    if trace:
        api.start_trace()

    block_times: list[int] = []
    run_totals: list[int] = []
    setup_totals: list[int] = []
    trial_counts: list[int] = []
    all_trials: list[dict[str, Any]] = []
    for _ in range(repeats):
        started = time.perf_counter_ns()
        trials = scenario.block(api)
        block_times.append(time.perf_counter_ns() - started)
        all_trials.extend(trials)
        trial_counts.append(len(trials))
        run_totals.append(sum(trial["run_ns"] for trial in trials))
        setup_totals.append(sum(trial["setup_ns"] for trial in trials))

    trial_runs = [trial["run_ns"] for trial in all_trials]
    model_times = [trial["model_time"] for trial in all_trials]
    outcomes = [trial["outcome"] for trial in all_trials]
    resets = [trial["reset_ns"] for trial in all_trials if trial["reset_ns"]]
    trace_lines = api.take_trace() if trace else None

    record = {
        "kind": "scenario",
        "workload": workload.name,
        "scenario": workload.scenario,
        "model": _model_display(path),
        "trials": trial_counts[0] if trial_counts else 0,
        "seed": list(workload.seed),
        "repeats": repeats,
        "warmup": warmup,
        "parity": parity,
        "load_ns": load_ns,
        "reset_ns": resets,
        "times_ns": block_times,
        "run_totals_ns": run_totals,
        "setup_totals_ns": setup_totals,
        "trial_runs_ns": trial_runs,
        "model_times": model_times,
        "outcomes": outcomes,
        "trial_details": all_trials,
        "median_ns": _median(block_times),
        "run_median_ns": _median(run_totals),
        "trial_median_ns": _median(trial_runs),
        "setup_median_ns": _median(setup_totals),
        "min_ns": int(min(block_times)) if block_times else 0,
        "max_ns": int(max(block_times)) if block_times else 0,
        "mean_ns": int(statistics.fmean(block_times)) if block_times else 0,
    }
    if trace_lines is not None:
        record["trace"] = trace_lines
    return record


def run_one(
    api: Any,
    workload: Workload | ScenarioWorkload,
    repeats: int,
    warmup: int,
    trace: bool = False,
    parity: bool = False,
) -> dict[str, Any]:
    if isinstance(workload, ScenarioWorkload):
        return run_scenario(api, workload, repeats, warmup, trace, parity)
    return run_synthetic(api, workload, repeats, warmup)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", choices=("lisp", "rust", "python"), required=True)
    parser.add_argument("--workload", action="append", default=[])
    parser.add_argument("--repeats", type=int, default=None)
    parser.add_argument("--warmup", type=int, default=None)
    parser.add_argument("--scale", type=float, default=1.0, help="multiply event counts")
    parser.add_argument(
        "--trace",
        action="store_true",
        help="include the measured block's model trace in the record",
    )
    parser.add_argument(
        "--parity",
        action="store_true",
        help="use the reduced stimulus set for parity checks",
    )
    parser.add_argument(
        "--overhead-calls",
        type=int,
        default=200,
        help="no-op RPC commands used to estimate transport overhead",
    )
    args = parser.parse_args()

    workloads = select(args.workload, args.scale)
    if not workloads:
        raise SystemExit("no workloads selected")

    api = RpcApi() if args.engine in ("lisp", "rust") else LocalApi()

    try:
        overhead: list[int] = []
        if api.backend == "rpc":
            for _ in range(args.overhead_calls):
                t0 = time.perf_counter_ns()
                api.ping()
                overhead.append(time.perf_counter_ns() - t0)
        print(
            "BENCH_META "
            + json.dumps(
                {
                    "engine": args.engine,
                    "backend": api.backend,
                    "python": sys.version.split()[0],
                    "overhead_ns": overhead,
                    "overhead_median_ns": int(statistics.median(overhead)) if overhead else None,
                }
            ),
            flush=True,
        )

        for workload in workloads:
            repeats = args.repeats if args.repeats is not None else workload.repeats
            warmup = args.warmup if args.warmup is not None else workload.warmup
            try:
                record = run_one(
                    api, workload, repeats, warmup, args.trace, args.parity
                )
            except Exception as exc:
                print(
                    "BENCH_ERROR "
                    + json.dumps({"workload": workload.name, "error": str(exc)}),
                    flush=True,
                )
                traceback.print_exc()
                return 1
            print(
                "BENCH_JSON "
                + json.dumps({"engine": args.engine, "backend": api.backend, **record}),
                flush=True,
            )
    finally:
        api.close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
