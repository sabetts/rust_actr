#!/usr/bin/env python3
"""Render benchmark summary.json records as a self-contained HTML/SVG report.

    python benchmarking/graph.py benchmarking/results/20261129T180251Z
    python benchmarking/graph.py benchmarking/results/20261129T180251Z/summary.json

No third-party plotting packages are required.  The report keeps the RPC pair
and the native pair separate, matching the benchmark's comparison design.
"""
from __future__ import annotations

import argparse
import html
import json
import math
import statistics
import sys
from pathlib import Path
from typing import Any, Callable, Iterable

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import compare  # noqa: E402

PAIRS = (
    {
        "key": "rpc",
        "title": "RPC pair",
        "base": "lisp",
        "other": "rust",
        "base_label": "Lisp RPC",
        "other_label": "Rust RPC",
        "other_short": "Rust",
        "base_color": "#d97706",
        "other_color": "#2563eb",
    },
    {
        "key": "native",
        "title": "Native pair",
        "base": "lisp-native",
        "other": "python",
        "base_label": "Lisp native",
        "other_label": "Rust Python",
        "other_short": "Rust-Python",
        "base_color": "#059669",
        "other_color": "#7c3aed",
    },
)

SKIP_PERFORMANCE = {"full-stack-multicycle-full-pct"}

ENGINE_SERIES = (
    {"engine": "lisp", "label": "Lisp RPC", "color": "#d97706", "pair": "RPC"},
    {"engine": "rust", "label": "Rust RPC", "color": "#2563eb", "pair": "RPC"},
    {"engine": "lisp-native", "label": "Lisp native", "color": "#059669", "pair": "Native"},
    {"engine": "python", "label": "Rust Python", "color": "#7c3aed", "pair": "Native"},
)

CSS = """
:root {
  --ink: #172033;
  --muted: #5d6677;
  --line: #d9dee8;
  --soft: #f3f5f9;
  --paper: #ffffff;
}
* { box-sizing: border-box; }
body {
  margin: 0;
  background: #eef1f6;
  color: var(--ink);
  font: 14px/1.45 "Segoe UI", Arial, sans-serif;
}
main { max-width: 1240px; margin: 0 auto; padding: 28px 22px 60px; }
h1 { margin: 0 0 4px; font-size: 30px; letter-spacing: -0.02em; }
h2 { margin: 0 0 8px; font-size: 21px; }
h3 { margin: 0 0 6px; font-size: 16px; }
p { margin: 6px 0; color: var(--muted); }
.card {
  background: var(--paper); border: 1px solid var(--line); border-radius: 10px;
  padding: 18px; margin: 18px 0; box-shadow: 0 1px 2px rgba(20, 30, 50, .04);
}
.meta { display: flex; flex-wrap: wrap; gap: 8px 22px; color: var(--muted); }
.meta strong { color: var(--ink); font-weight: 600; }
.chart { width: 100%; height: auto; display: block; margin-top: 8px; }
.svg-wrap svg { width: 100%; height: auto; display: block; margin-top: 8px; }
.chart-block { margin-top: 8px; }
.scale-toggle { display: inline-flex; border: 1px solid var(--line); border-radius: 6px; overflow: hidden; }
.scale-toggle button { border: 0; background: var(--paper); color: var(--muted); padding: 4px 11px; font: inherit; font-size: 12px; cursor: pointer; }
.scale-toggle button + button { border-left: 1px solid var(--line); }
.scale-toggle button.active { background: var(--ink); color: var(--paper); }
.svg-variant[hidden] { display: none; }
details.values { margin-top: 8px; }
details.values summary { font-size: 12px; }
.tabs { display: flex; gap: 4px; border-bottom: 1px solid var(--line); margin: 14px 0 10px; }
.tab-button { border: 0; background: transparent; padding: 8px 13px; cursor: pointer; color: var(--muted); border-bottom: 2px solid transparent; font: inherit; }
.tab-button.active { color: var(--ink); border-bottom-color: var(--ink); font-weight: 600; }
.tab-panel[hidden] { display: none; }
.note { font-size: 12px; color: var(--muted); }
details { margin-top: 10px; }
summary { cursor: pointer; color: var(--muted); }
table { border-collapse: collapse; width: 100%; font-size: 13px; margin-top: 10px; }
th, td { border-bottom: 1px solid var(--line); padding: 7px 8px; text-align: right; }
th:first-child, td:first-child { text-align: left; }
th { color: var(--muted); font-weight: 600; background: var(--soft); }
code { background: var(--soft); padding: 1px 4px; border-radius: 4px; }
.legend { display: flex; flex-wrap: wrap; gap: 14px; color: var(--muted); font-size: 12px; }
.swatch { width: 10px; height: 10px; display: inline-block; border-radius: 2px; margin-right: 5px; }
"""


def _record_median_ns(record: dict[str, Any], metric: str) -> float:
    values = record.get(metric) or []
    if values:
        return float(statistics.median(values))
    return float(record.get("median_ns") or 0.0)


def _percentile(values: Iterable[int | float], fraction: float) -> float:
    ordered = sorted(float(value) for value in values)
    if not ordered:
        return 0.0
    index = max(0, min(len(ordered) - 1, math.ceil(fraction * len(ordered)) - 1))
    return ordered[index]


def _ms(ns: float | None) -> float | None:
    if ns is None:
        return None
    return ns / 1e6


def _fmt_ms(value: float | None) -> str:
    if value is None:
        return "-"
    if value >= 1000:
        return f"{value:,.0f}"
    if value >= 100:
        return f"{value:.0f}"
    if value >= 10:
        return f"{value:.1f}"
    return f"{value:.2f}"


def _fmt_ratio(value: float | None) -> str:
    return "-" if value is None else f"{value:.2f}x"


def _esc(value: Any) -> str:
    return html.escape(str(value), quote=True)


def _svg_text(x: float, y: float, text: str, size: int = 12,
              anchor: str = "start", fill: str = "#172033",
              weight: str = "400") -> str:
    return (
        f'<text x="{x:.1f}" y="{y:.1f}" font-size="{size}" '
        f'text-anchor="{anchor}" fill="{fill}" font-weight="{weight}">'
        f'{_esc(text)}</text>'
    )


def _scale(values: list[float], log: bool = True) -> tuple[float, float, Callable[[float], float], list[float]]:
    positive = [value for value in values if value > 0]
    if not positive:
        return 0.0, 1.0, lambda value: 0.0, [0.0, 1.0]
    low = min(positive)
    high = max(positive)
    use_log = log and low > 0 and high / low >= 20.0
    if use_log:
        low_power = math.floor(math.log10(low))
        high_power = math.ceil(math.log10(high))
        if high_power <= low_power:
            high_power = low_power + 1
        domain_low = 10.0 ** low_power
        domain_high = 10.0 ** high_power
        ticks: list[float] = []
        for power in range(low_power, high_power + 1):
            for multiplier in (1.0, 2.0, 5.0):
                tick = multiplier * (10.0 ** power)
                if domain_low <= tick <= domain_high:
                    ticks.append(tick)
        if len(ticks) > 8:
            ticks = [10.0 ** power for power in range(low_power, high_power + 1)]
        log_low = math.log10(domain_low)
        span = math.log10(domain_high) - log_low

        def position(value: float) -> float:
            if value <= 0:
                return 0.0
            return (math.log10(value) - log_low) / span

        return domain_low, domain_high, position, ticks
    domain_low = 0.0
    domain_high = high * 1.12
    ticks = [domain_high * index / 4.0 for index in range(5)]

    def position(value: float) -> float:
        return (value - domain_low) / (domain_high - domain_low)

    return domain_low, domain_high, position, ticks


def _chart_frame(
    title: str,
    subtitle: str,
    width: int,
    height: int,
    body: list[str],
    legend: list[tuple[str, str]],
) -> str:
    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" '
        f'width="{width}" height="{height}" role="img">',
        f'<rect width="{width}" height="{height}" fill="#ffffff"/>',
        _svg_text(24, 30, title, 18, weight="600"),
        _svg_text(24, 50, subtitle, 12, fill="#5d6677"),
    ]
    legend_x = 24
    for name, color in legend:
        parts.append(f'<rect x="{legend_x}" y="62" width="10" height="10" rx="2" fill="{color}"/>')
        parts.append(_svg_text(legend_x + 15, 71, name, 11, fill="#5d6677"))
        legend_x += 18 + max(72, len(name) * 6.4)
    parts.extend(body)
    parts.append("</svg>")
    return "\n".join(parts)


def _bar_chart(
    title: str,
    subtitle: str,
    groups: list[tuple[str, list[float]]],
    series: list[tuple[str, str]],
    log: bool = True,
    pair_gap_after: int | None = None,
) -> str:
    if not groups:
        return _empty_svg(title, "No records")
    width = 1080
    left = 232.0
    right = 112.0
    top = 88.0
    bottom = 58.0
    bar_height = 15.0
    bar_gap = 4.0
    pair_gap = 10.0 if pair_gap_after is not None else 0.0
    group_height = (
        len(series) * bar_height
        + (len(series) - 1) * bar_gap
        + pair_gap
        + 16.0
    )
    height = top + bottom + len(groups) * group_height
    plot_width = width - left - right
    all_values = [value for _, values in groups for value in values if value is not None]
    domain_low, domain_high, position, ticks = _scale(all_values, log=log)
    body: list[str] = []

    def x(value: float) -> float:
        return left + plot_width * position(value)

    axis_bottom = height - bottom
    for tick in ticks:
        tick_x = x(tick)
        body.append(
            f'<line x1="{tick_x:.1f}" y1="{top - 6:.1f}" x2="{tick_x:.1f}" '
            f'y2="{axis_bottom:.1f}" stroke="#e7ebf2" stroke-width="1"/>'
        )
        body.append(_svg_text(tick_x, axis_bottom + 20, _fmt_ms(tick), 10,
                              anchor="middle", fill="#7b8496"))
    body.append(
        f'<line x1="{left:.1f}" y1="{top - 6:.1f}" x2="{left:.1f}" '
        f'y2="{axis_bottom:.1f}" stroke="#9aa4b6" stroke-width="1"/>'
    )
    body.append(_svg_text(left + plot_width / 2, height - 14, "milliseconds",
                          11, anchor="middle", fill="#5d6677"))

    for group_index, (label, values) in enumerate(groups):
        group_top = top + group_index * group_height
        body.append(_svg_text(left - 12, group_top + group_height / 2 + 4,
                              label if len(label) <= 31 else label[:28] + "...",
                              11, anchor="end", fill="#344054"))
        for series_index, (value, (series_name, color)) in enumerate(zip(values, series)):
            if value is None:
                continue
            bar_y = group_top + 6 + series_index * (bar_height + bar_gap)
            if pair_gap_after is not None and series_index > pair_gap_after:
                bar_y += pair_gap
            end_x = x(max(value, domain_low))
            bar_width = max(0.8, end_x - left)
            body.append(
                f'<rect x="{left:.1f}" y="{bar_y:.1f}" width="{bar_width:.1f}" '
                f'height="{bar_height:.1f}" rx="2" fill="{color}">'
                f'<title>{_esc(series_name)}: {_fmt_ms(value)} ms</title></rect>'
            )
            label_x = end_x + 5
            anchor = "start"
            if label_x > width - right + 40:
                label_x = end_x - 5
                anchor = "end"
            body.append(_svg_text(label_x, bar_y + bar_height - 3,
                                  f"{_fmt_ms(value)} ms", 10, anchor=anchor,
                                  fill="#344054"))

    legend = [(name, color) for name, color in series]
    return _chart_frame(title, subtitle, width, int(height), body, legend)


def _speedup_chart(
    title: str,
    subtitle: str,
    groups: list[tuple[str, float]],
    color_positive: str,
    color_negative: str,
) -> str:
    if not groups:
        return _empty_svg(title, "No records")
    width = 1080
    left = 232.0
    right = 112.0
    top = 88.0
    bottom = 58.0
    bar_height = 24.0
    group_height = bar_height + 16.0
    height = top + bottom + len(groups) * group_height
    plot_width = width - left - right
    ratios = [max(value, 1e-6) for _, value in groups]
    logs = [math.log(value) for value in ratios] + [0.0]
    log_low = min(logs)
    log_high = max(logs)
    if log_high - log_low < 0.5:
        log_low, log_high = -0.5, 0.5
    padding = max(0.08, (log_high - log_low) * 0.08)
    log_low -= padding
    log_high += padding

    def x(value: float) -> float:
        return left + plot_width * ((math.log(max(value, 1e-6)) - log_low) / (log_high - log_low))

    body: list[str] = []
    axis_bottom = height - bottom
    tick_candidates = [0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0]
    ticks = [
        value for value in tick_candidates
        if math.exp(log_low) <= value <= math.exp(log_high)
    ]
    if len(ticks) > 7:
        ticks = ticks[::2]
    if 1.0 not in ticks:
        ticks.append(1.0)
        ticks.sort()
    for tick in ticks:
        tick_x = x(tick)
        body.append(
            f'<line x1="{tick_x:.1f}" y1="{top - 6:.1f}" x2="{tick_x:.1f}" '
            f'y2="{axis_bottom:.1f}" stroke="#e7ebf2" stroke-width="1"/>'
        )
        body.append(_svg_text(tick_x, axis_bottom + 20, f"{tick:g}x", 10,
                              anchor="middle", fill="#7b8496"))
    center = x(1.0)
    body.append(
        f'<line x1="{center:.1f}" y1="{top - 6:.1f}" x2="{center:.1f}" '
        f'y2="{axis_bottom:.1f}" stroke="#475467" stroke-width="1.5" '
        f'stroke-dasharray="4 3"/>'
    )
    body.append(_svg_text(center, axis_bottom + 37, "parity", 10,
                          anchor="middle", fill="#475467"))
    body.append(_svg_text(left + plot_width / 2, height - 12,
                          "time ratio (log scale)", 11,
                          anchor="middle", fill="#5d6677"))

    for group_index, (label, value) in enumerate(groups):
        group_top = top + group_index * group_height
        bar_y = group_top + 4
        body.append(_svg_text(left - 12, bar_y + bar_height - 7,
                              label if len(label) <= 31 else label[:28] + "...",
                              11, anchor="end", fill="#344054"))
        end_x = x(value)
        bar_x = min(center, end_x)
        bar_width = abs(end_x - center)
        color = color_positive if value >= 1.0 else color_negative
        body.append(
            f'<rect x="{bar_x:.1f}" y="{bar_y:.1f}" width="{bar_width:.1f}" '
            f'height="{bar_height:.1f}" rx="2" fill="{color}">'
            f'<title>{_esc(label)}: {value:.2f}x</title></rect>'
        )
        label_x = end_x + 6 if value >= 1.0 else end_x - 6
        anchor = "start" if value >= 1.0 else "end"
        body.append(_svg_text(label_x, bar_y + bar_height - 7,
                              f"{value:.2f}x", 10, anchor=anchor,
                              fill="#344054"))

    legend = [("faster than Lisp", color_positive), ("slower than Lisp", color_negative)]
    return _chart_frame(title, subtitle, width, int(height), body, legend)


def _empty_svg(title: str, message: str) -> str:
    width = 900
    height = 120
    body = [_svg_text(width / 2, 76, message, 14, anchor="middle", fill="#7b8496")]
    return _chart_frame(title, "", width, height, body, [])


def _data_index(records: Iterable[dict[str, Any]]) -> dict[str, dict[str, dict[str, Any]]]:
    result: dict[str, dict[str, dict[str, Any]]] = {}
    for record in records:
        result.setdefault(record["engine"], {})[record["workload"]] = record
    return result


def _pair_groups(
    data: dict[str, dict[str, dict[str, Any]]],
    pair: dict[str, str],
    metric: str,
) -> list[tuple[str, list[float]]]:
    base = data.get(pair["base"], {})
    other = data.get(pair["other"], {})
    names = sorted(
        (
            name
            for name in base
            if name in other
            and name not in SKIP_PERFORMANCE
            and base[name].get("kind") == "scenario"
            and other[name].get("kind") == "scenario"
        ),
        key=lambda name: _record_median_ns(base[name], metric),
        reverse=True,
    )
    return [
        (
            name,
            [
                _record_median_ns(base[name], metric) / 1e6,
                _record_median_ns(other[name], metric) / 1e6,
            ],
        )
        for name in names
    ]


def _combined_names(
    data: dict[str, dict[str, dict[str, Any]]],
    engines: Iterable[str],
) -> list[str]:
    names: set[str] = set()
    for engine in engines:
        for name, record in data.get(engine, {}).items():
            if name in SKIP_PERFORMANCE:
                continue
            if record.get("kind") == "scenario":
                names.add(name)
    sort_engine = "lisp" if "lisp" in data else next(iter(engines))
    return sorted(
        names,
        key=lambda name: _record_median_ns(data[sort_engine][name], "times_ns")
        if name in data.get(sort_engine, {})
        else 0.0,
        reverse=True,
    )


def _combined_groups(
    data: dict[str, dict[str, dict[str, Any]]],
    metric: str,
) -> list[tuple[str, list[float | None]]]:
    engines = [entry["engine"] for entry in ENGINE_SERIES]
    names = _combined_names(data, engines)
    groups: list[tuple[str, list[float | None]]] = []
    for name in names:
        values: list[float | None] = []
        for engine in engines:
            record = data.get(engine, {}).get(name)
            values.append(
                _record_median_ns(record, metric) / 1e6 if record else None
            )
        groups.append((name, values))
    return groups


def _combined_table(
    data: dict[str, dict[str, dict[str, Any]]],
    metric: str,
    metric_label: str,
) -> str:
    engines = [entry["engine"] for entry in ENGINE_SERIES]
    names = _combined_names(data, engines)
    rows = []
    for name in names:
        records = [data.get(engine, {}).get(name) for engine in engines]
        values = [
            _record_median_ns(record, metric) / 1e6 if record else None
            for record in records
        ]
        trials = next(
            (record.get("trials", "-") for record in records if record), "-"
        )
        rpc_ratio = (
            values[0] / values[1] if values[0] is not None and values[1] else None
        )
        native_ratio = (
            values[2] / values[3] if values[2] is not None and values[3] else None
        )
        rows.append(
            [
                name,
                str(trials),
                _fmt_ms(values[0]),
                _fmt_ms(values[1]),
                _fmt_ratio(rpc_ratio),
                _fmt_ms(values[2]),
                _fmt_ms(values[3]),
                _fmt_ratio(native_ratio),
            ]
        )
    return _table(
        [
            "scenario",
            "trials",
            f"Lisp RPC {metric_label}",
            f"Rust RPC {metric_label}",
            "RPC ratio",
            f"Lisp native {metric_label}",
            f"Rust Python {metric_label}",
            "native ratio",
        ],
        rows,
    )


def _latency_table(
    data: dict[str, dict[str, dict[str, Any]]],
    pair: dict[str, str],
) -> str:
    base = data.get(pair["base"], {})
    other = data.get(pair["other"], {})
    names = sorted(
        (
            name
            for name in base
            if name in other
            and name not in SKIP_PERFORMANCE
            and base[name].get("kind") == "scenario"
            and other[name].get("kind") == "scenario"
        ),
        key=lambda name: _record_median_ns(base[name], "times_ns"),
        reverse=True,
    )
    rows = []
    for name in names:
        base_runs = base[name].get("trial_runs_ns") or []
        other_runs = other[name].get("trial_runs_ns") or []
        rows.append(
            [
                name,
                _fmt_ms(_percentile(base_runs, 0.50) / 1e6),
                _fmt_ms(_percentile(base_runs, 0.95) / 1e6),
                _fmt_ms(_percentile(other_runs, 0.50) / 1e6),
                _fmt_ms(_percentile(other_runs, 0.95) / 1e6),
            ]
        )
    return _table(
        [
            "scenario",
            f"{pair['base_label']} P50",
            f"{pair['base_label']} P95",
            f"{pair['other_label']} P50",
            f"{pair['other_label']} P95",
        ],
        rows,
    )


def _details_table(table: str) -> str:
    return (
        '<details class="values"><summary>Show values</summary>'
        f"{table}</details>"
    )


def _scale_chart(
    svg: dict[str, str],
    name: str,
    alt: str,
    default: str = "linear",
) -> str:
    buttons = []
    variants = []
    for scale in ("linear", "log"):
        active = "active" if scale == default else ""
        pressed = "true" if scale == default else "false"
        buttons.append(
            f'<button type="button" data-scale="{scale}" class="{active}" '
            f'aria-pressed="{pressed}">{scale.title()}</button>'
        )
        hidden = "" if scale == default else " hidden"
        variants.append(
            f'<div class="svg-variant" data-scale="{scale}"{hidden}>'
            f'<div class="svg-wrap" role="img" aria-label="{_esc(alt)}">'
            f'{svg[name + "-" + scale]}</div></div>'
        )
    return (
        f'<div class="chart-block" data-chart="{name}">'
        f'<div class="scale-toggle" role="group" aria-label="Time scale">'
        + "".join(buttons)
        + "</div>"
        + "".join(variants)
        + "</div>"
    )


def _pair_speedups(
    data: dict[str, dict[str, dict[str, Any]]],
    pair: dict[str, str],
    metric: str,
) -> list[tuple[str, float]]:
    base = data.get(pair["base"], {})
    other = data.get(pair["other"], {})
    names = sorted(
        (
            name
            for name in base
            if name in other
            and name not in SKIP_PERFORMANCE
            and base[name].get("kind") == "scenario"
            and other[name].get("kind") == "scenario"
        ),
        key=lambda name: _record_median_ns(base[name], metric),
        reverse=True,
    )
    result = []
    for name in names:
        base_value = _record_median_ns(base[name], metric)
        other_value = _record_median_ns(other[name], metric)
        result.append((name, base_value / other_value if other_value else 0.0))
    return result


def _latency_groups(
    data: dict[str, dict[str, dict[str, Any]]],
    pair: dict[str, str],
) -> list[tuple[str, list[float]]]:
    base = data.get(pair["base"], {})
    other = data.get(pair["other"], {})
    names = sorted(
        (
            name
            for name in base
            if name in other
            and name not in SKIP_PERFORMANCE
            and base[name].get("kind") == "scenario"
            and other[name].get("kind") == "scenario"
        ),
        key=lambda name: _record_median_ns(base[name], "times_ns"),
        reverse=True,
    )
    groups = []
    for name in names:
        base_runs = base[name].get("trial_runs_ns") or []
        other_runs = other[name].get("trial_runs_ns") or []
        groups.append(
            (
                name,
                [
                    _percentile(base_runs, 0.50) / 1e6,
                    _percentile(base_runs, 0.95) / 1e6,
                    _percentile(other_runs, 0.50) / 1e6,
                    _percentile(other_runs, 0.95) / 1e6,
                ],
            )
        )
    return groups


def _engine_feature_groups(
    data: dict[str, dict[str, dict[str, Any]]],
) -> list[tuple[str, list[float]]]:
    names: list[str] = []
    for records in data.values():
        for record in records.values():
            if record.get("kind") != "scenario" and record["workload"] not in names:
                names.append(record["workload"])
    engines = [engine for engine in ("lisp", "rust", "python") if engine in data]
    groups = []
    for name in names:
        values = []
        for engine in engines:
            record = data[engine].get(name)
            values.append(_record_median_ns(record, "times_ns") / 1e6 if record else 0.0)
        groups.append((name, values))
    return groups


def _table(headers: list[str], rows: list[list[str]]) -> str:
    head = "".join(f"<th>{_esc(cell)}</th>" for cell in headers)
    body = "".join(
        "<tr>" + "".join(f"<td>{_esc(cell)}</td>" for cell in row) + "</tr>"
        for row in rows
    )
    return f"<table><thead><tr>{head}</tr></thead><tbody>{body}</tbody></table>"


def _pair_table(
    data: dict[str, dict[str, dict[str, Any]]],
    pair: dict[str, str],
) -> str:
    base = data.get(pair["base"], {})
    other = data.get(pair["other"], {})
    names = sorted(
        (
            name
            for name in base
            if name in other
            and name not in SKIP_PERFORMANCE
            and base[name].get("kind") == "scenario"
            and other[name].get("kind") == "scenario"
        ),
        key=lambda name: _record_median_ns(base[name], "times_ns"),
        reverse=True,
    )
    rows = []
    for name in names:
        base_full = _record_median_ns(base[name], "times_ns") / 1e6
        other_full = _record_median_ns(other[name], "times_ns") / 1e6
        base_run = _record_median_ns(base[name], "run_totals_ns") / 1e6
        other_run = _record_median_ns(other[name], "run_totals_ns") / 1e6
        rows.append(
            [
                name,
                str(base[name].get("trials", "-")),
                _fmt_ms(base_full),
                _fmt_ms(other_full),
                _fmt_ratio(base_full / other_full if other_full else None),
                _fmt_ms(base_run),
                _fmt_ms(other_run),
                _fmt_ratio(base_run / other_run if other_run else None),
            ]
        )
    return _table(
        [
            "scenario",
            "trials",
            f"{pair['base_label']} full ms",
            f"{pair['other_label']} full ms",
            "full ratio",
            f"{pair['base_label']} run ms",
            f"{pair['other_label']} run ms",
            "run ratio",
        ],
        rows,
    )


def _read_meta(paths: list[Path]) -> dict[str, Any]:
    for path in compare.discover(paths):
        try:
            value = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        if isinstance(value, dict):
            host = value.get("host")
            if isinstance(host, dict):
                meta = dict(host)
                if value.get("created"):
                    meta["created"] = value["created"]
                return meta
    return {}


def _meta_html(meta: dict[str, Any]) -> str:
    pieces = []
    created = meta.get("created")
    if created:
        pieces.append(f"<span><strong>Run:</strong> {_esc(created)}</span>")
    for key, label in (
        ("git_commit", "Commit"),
        ("platform", "Platform"),
        ("cpu_model", "CPU"),
        ("processor", "Processor"),
        ("sbcl", "SBCL"),
        ("rustc", "rustc"),
        ("python", "Python"),
    ):
        value = meta.get(key)
        if value:
            pieces.append(f"<span><strong>{_esc(label)}:</strong> {_esc(value)}</span>")
    return "".join(pieces)


def generate(
    paths: list[Path],
    out_dir: Path | None = None,
    workload_filter: list[str] | None = None,
) -> dict[str, Path]:
    files = compare.discover(paths)
    if not files:
        raise RuntimeError("no result files found")
    records: list[dict[str, Any]] = []
    for path in files:
        records.extend(compare.records_from(path))
    if workload_filter:
        wanted = set(workload_filter)
        records = [record for record in records if record["workload"] in wanted]
    if not records:
        raise RuntimeError("no benchmark records selected")

    if out_dir is None:
        first = paths[0]
        out_dir = first / "graphs" if first.is_dir() else first.parent / "graphs"
    out_dir.mkdir(parents=True, exist_ok=True)

    data = _data_index(records)
    meta = _read_meta(paths)
    svg: dict[str, str] = {}

    def add(name: str, content: str) -> None:
        svg[name] = content
        (out_dir / f"{name}.svg").write_text(content, encoding="utf-8")

    rpc = PAIRS[0]
    native = PAIRS[1]
    combined_series = [(entry["label"], entry["color"]) for entry in ENGINE_SERIES]
    full_groups = _combined_groups(data, "times_ns")
    run_groups = _combined_groups(data, "run_totals_ns")
    engine_feature_groups = _engine_feature_groups(data)
    engine_feature_engines = [engine for engine in ("lisp", "rust", "python") if engine in data]

    def add_time(
        name: str,
        title: str,
        subtitle: str,
        groups: list[tuple[str, list[float | None]]],
        series: list[tuple[str, str]],
        pair_gap_after: int | None = None,
        scale_label: bool = True,
    ) -> None:
        add(
            f"{name}-log",
            _bar_chart(
                title,
                subtitle + (" Log scale." if scale_label else ""),
                groups,
                series,
                log=True,
                pair_gap_after=pair_gap_after,
            ),
        )
        add(
            f"{name}-linear",
            _bar_chart(
                title,
                subtitle + (" Linear scale." if scale_label else ""),
                groups,
                series,
                log=False,
                pair_gap_after=pair_gap_after,
            ),
        )

    add_time(
        "engine-features",
        "Engine Features",
        "Median wall time per workload.",
        engine_feature_groups,
        [(engine, {"lisp": "#d97706", "rust": "#2563eb", "python": "#7c3aed"}[engine])
         for engine in engine_feature_engines],
    )
    add_time(
        "times-full",
        "Full scenario",
        "includes reset, setup, run, and outcome handling.",
        full_groups,
        combined_series,
        scale_label=False,
    )
    add_time(
        "times-run",
        "Run phase",
        "Sum of run calls only.",
        run_groups,
        combined_series,
    )
    add(
        "rpc-speedup",
        _speedup_chart(
            "RPC full-scenario comparison",
            "Lisp RPC time divided by Rust RPC time.",
            _pair_speedups(data, rpc, "times_ns"),
            rpc["other_color"],
            rpc["base_color"],
        ),
    )
    add(
        "native-speedup",
        _speedup_chart(
            "Native full-scenario comparison",
            "Lisp-native time divided by Rust-Python time.",
            _pair_speedups(data, native, "times_ns"),
            native["other_color"],
            native["base_color"],
        ),
    )
    add_time(
        "native-latency",
        "Native pair: per-trial latency",
        "P50 and P95 trial-run wall time.",
        _latency_groups(data, native),
        [
            (f"{native['base_label']} P50", native["base_color"]),
            (f"{native['base_label']} P95", "#6ee7b7"),
            (f"{native['other_label']} P50", native["other_color"]),
            (f"{native['other_label']} P95", "#c4b5fd"),
        ],
    )

    def inline_svg(name: str, alt: str) -> str:
        return (
            f'<div class="svg-wrap" role="img" aria-label="{_esc(alt)}">'
            f'{svg[name]}</div>'
        )

    engine_feature_table = ""
    if engine_feature_groups:
        rows = []
        for name, values in engine_feature_groups:
            rows.append([name] + [_fmt_ms(value) if value else "-" for value in values])
        engine_feature_table = _table(["workload"] + engine_feature_engines, rows)

    full_table = _combined_table(data, "times_ns", "full ms")
    run_table = _combined_table(data, "run_totals_ns", "run ms")
    latency_table = _latency_table(data, native)

    html_parts = [
        "<!doctype html>",
        '<html lang="en"><head><meta charset="utf-8">',
        '<meta name="viewport" content="width=device-width, initial-scale=1">',
        "<title>ACT-R benchmark comparison</title>",
        f"<style>{CSS}</style></head><body><main>",
        "<h1>ACT-R benchmark comparison</h1>",
        '<p>Four engines are shown together in the time charts, grouped by RPC pair and native pair. '
        "Use the scale control on each time chart to switch between log and linear axes.</p>",
        f'<div class="meta">{_meta_html(meta)}</div>',
    ]

    if engine_feature_groups:
        html_parts.extend(
            [
                '<div class="card"><h2>Engine feature workloads</h2>',
                '<p>The engine workloads are controlled kernel microbenchmarks with fixed event counts covering production firing, retrieval, declarative-memory scans, and partial matching.</p>',
                _scale_chart(svg, "engine-features", "Engine feature workload chart"),
                _details_table(engine_feature_table),
                "</div>",
            ]
        )

    html_parts.extend(
        [
            '<div class="card"><h2>Scenario Time Comparison</h2>',
            "<p>Scenarios are end-to-end tasks including ACT-R tutorials, "
            "test tasks, and a full-stack multimodal battery.</p>",
            '<div class="tab-group">',
            '<div class="tabs" role="tablist" aria-label="Time comparison view">',
            '<button type="button" class="tab-button active" data-tab="full" role="tab" '
            'aria-selected="true" aria-controls="tab-full">Full scenario</button>',
            '<button type="button" class="tab-button" data-tab="run" role="tab" '
            'aria-selected="false" aria-controls="tab-run">Run phase</button>',
            "</div>",
            '<div class="tab-panel" id="tab-full" data-tab="full" role="tabpanel">',
            '<p>Includes reset, setup, run, and outcome handling.</p>',
            _scale_chart(svg, "times-full", "Full-scenario four-engine chart"),
            _details_table(full_table),
            "</div>",
            '<div class="tab-panel" id="tab-run" data-tab="run" role="tabpanel" hidden>',
            '<p>Sum of run calls only; diagnostic view including the run-command boundary.</p>',
            _scale_chart(svg, "times-run", "Run-phase four-engine chart"),
            _details_table(run_table),
            "</div>",
            "</div>",
            "</div>",
            '<div class="card"><h2>Relative Speed Comparison</h2>',
            '<div class="tab-group">',
            '<div class="tabs" role="tablist" aria-label="Relative speed comparison">',
            '<button type="button" class="tab-button active" data-tab="rpc" role="tab" '
            'aria-selected="true" aria-controls="speedup-rpc">RPC pair</button>',
            '<button type="button" class="tab-button" data-tab="native" role="tab" '
            'aria-selected="false" aria-controls="speedup-native">Native pair</button>',
            "</div>",
            '<div class="tab-panel" id="speedup-rpc" data-tab="rpc" role="tabpanel">',
            "<p>Lisp RPC time divided by Rust RPC time. Values above 1.00x mean Rust RPC "
            "is faster.</p>",
            inline_svg("rpc-speedup", "RPC speedup chart"),
            "</div>",
            '<div class="tab-panel" id="speedup-native" data-tab="native" role="tabpanel" hidden>',
            "<p>Lisp native time divided by Rust Python time. Values above 1.00x mean Rust "
            "Python is faster.</p>",
            inline_svg("native-speedup", "Native speedup chart"),
            "</div>",
            "</div>",
            "</div>",
            '<div class="card"><h2>Native per-trial latency</h2>',
            "<p>P50 is the median trial-run time: half of trials were faster and half slower.</p>"
            "<p>P95 is the 95th percentile: 95% of trials were at or below this time, showing "
            "tail latency. Each sample measures the trial's model run call, excluding reset, "
            "setup, and post-run handling.</p>",
            _scale_chart(svg, "native-latency", "Native per-trial latency chart"),
            _details_table(latency_table),
            "</div>",
            "</main>",
            "<script>",
            "(function () {",
            "  document.querySelectorAll('.chart-block').forEach(function (block) {",
            "    var buttons = block.querySelectorAll('.scale-toggle button');",
            "    var variants = block.querySelectorAll('.svg-variant');",
            "    buttons.forEach(function (button) {",
            "      button.addEventListener('click', function () {",
            "        var scale = button.getAttribute('data-scale');",
            "        buttons.forEach(function (candidate) {",
            "          var active = candidate === button;",
            "          candidate.classList.toggle('active', active);",
            "          candidate.setAttribute('aria-pressed', active ? 'true' : 'false');",
            "        });",
            "        variants.forEach(function (variant) {",
            "          variant.hidden = variant.getAttribute('data-scale') !== scale;",
            "        });",
            "      });",
            "    });",
            "  });",
            "  document.querySelectorAll('.tab-group').forEach(function (root) {",
            "    var tabs = root.querySelectorAll('.tab-button');",
            "    var panels = root.querySelectorAll('.tab-panel');",
            "    tabs.forEach(function (tab) {",
            "      tab.addEventListener('click', function () {",
            "        var name = tab.getAttribute('data-tab');",
            "        tabs.forEach(function (candidate) {",
            "          var active = candidate === tab;",
            "          candidate.classList.toggle('active', active);",
            "          candidate.setAttribute('aria-selected', active ? 'true' : 'false');",
            "        });",
            "        panels.forEach(function (panel) {",
            "          panel.hidden = panel.getAttribute('data-tab') !== name;",
            "        });",
            "      });",
            "    });",
            "  });",
            "})();",
            "</script>",
            "</body></html>",
        ]
    )
    index_path = out_dir / "index.html"
    index_path.write_text("\n".join(html_parts), encoding="utf-8")
    return {
        "index": index_path,
        "graphs": out_dir,
        **{name: out_dir / f"{name}.svg" for name in svg},
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", nargs="+", type=Path)
    parser.add_argument("--out-dir", type=Path, default=None)
    parser.add_argument("--workload", action="append", default=[])
    args = parser.parse_args()
    try:
        result = generate(args.paths, args.out_dir, args.workload)
    except Exception as exc:
        print(f"graph: {exc}", file=sys.stderr)
        return 1
    print(f"report: {result['index']}")
    print(f"graphs: {result['graphs']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
