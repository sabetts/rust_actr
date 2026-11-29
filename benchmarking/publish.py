#!/usr/bin/env python3
"""Publish the latest benchmark report for one platform.

Examples::

    python benchmarking/publish.py --platform windows \
        --results benchmarking/results/20261129T180251Z

    python benchmarking/publish.py --refresh-hub

Reports are written to ``benchmarking/published_benchmarks/<platform>/index.html``
and linked from ``benchmarking/published_benchmarks/index.html``.  Raw results,
logs, and standalone SVG files stay out of the published tree.
"""
from __future__ import annotations

import argparse
import json
import os
import sys
import tempfile
from html import escape
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
DEFAULT_SITE = HERE / "published_benchmarks"
EXPECTED_ENGINES = ("lisp", "rust", "python", "lisp-native")
PLATFORMS = (
    ("windows", "Windows"),
    ("linux", "Linux"),
    ("macos", "macOS"),
)

sys.path.insert(0, str(HERE))
import graph  # noqa: E402

HUB_CSS = """
:root {
  color-scheme: light dark;
  --bg: #f7f8fa;
  --paper: #ffffff;
  --ink: #172033;
  --muted: #5d6677;
  --line: #dfe4ec;
  --accent: #2563eb;
}
* { box-sizing: border-box; }
body {
  margin: 0;
  background: var(--bg);
  color: var(--ink);
  font: 16px/1.5 system-ui, -apple-system, "Segoe UI", sans-serif;
}
main { max-width: 760px; margin: 0 auto; padding: 56px 24px 72px; }
h1 { margin: 0 0 10px; font-size: clamp(28px, 6vw, 44px); }
.intro { max-width: 640px; margin: 0 0 28px; color: var(--muted); }
.reports { display: grid; gap: 12px; padding: 0; margin: 0; list-style: none; }
.report {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 20px;
  min-height: 76px;
  padding: 18px 20px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--paper);
  color: inherit;
  text-decoration: none;
}
a.report:hover { border-color: var(--accent); }
a.report:focus-visible { outline: 3px solid color-mix(in srgb, var(--accent) 35%, transparent); outline-offset: 2px; }
.name { font-size: 18px; font-weight: 650; }
.status { color: var(--muted); font-size: 14px; }
.pending { opacity: 0.62; }
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #111318;
    --paper: #191c23;
    --ink: #f1f4f8;
    --muted: #a4adbb;
    --line: #2c313b;
    --accent: #7aa2ff;
  }
}
""".strip()


def platform_family(value: str) -> str | None:
    name = value.strip().lower()
    if name.startswith(("windows", "win32", "cygwin")):
        return "windows"
    if name.startswith("linux"):
        return "linux"
    if name.startswith(("darwin", "macos", "mac os")):
        return "macos"
    return None


def load_summary(results: Path) -> tuple[Path, dict[str, Any]]:
    path = results / "summary.json" if results.is_dir() else results
    if path.name != "summary.json" or not path.is_file():
        raise ValueError(f"expected a summary.json or result directory: {results}")
    try:
        summary = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        raise ValueError(f"cannot read {path}: {exc}") from exc
    if not isinstance(summary, dict):
        raise ValueError(f"{path} is not a benchmark summary")
    return path, summary


def validate_summary(
    summary: dict[str, Any],
    platform: str,
) -> None:
    host = summary.get("host") or {}
    raw_platform = str(host.get("platform") or "")
    detected = platform_family(raw_platform)
    if detected is None:
        raise ValueError(f"cannot determine platform from host.platform={raw_platform!r}")
    if detected != platform:
        raise ValueError(
            f"result host is {detected} ({raw_platform}), not requested {platform}"
        )

    present: set[str] = set()
    for engine, data in (summary.get("engines") or {}).items():
        if isinstance(data, dict) and data.get("workloads"):
            present.add(engine)
    if not present:
        for record in summary.get("results") or []:
            engine = record.get("engine")
            if engine:
                present.add(engine)
    missing = sorted(set(EXPECTED_ENGINES) - present)
    if missing:
        raise ValueError("summary is missing engines: " + ", ".join(missing))


def render_report(results: Path) -> str:
    with tempfile.TemporaryDirectory(prefix="actr-benchmark-report-") as temp:
        rendered = graph.generate([results], Path(temp))
        index = rendered["index"]
        html = index.read_text(encoding="utf-8")
    if not html.lstrip().lower().startswith("<!doctype html>"):
        raise ValueError("generated report is not an HTML document")
    if "<script src=" in html or '<link rel="stylesheet"' in html:
        raise ValueError("generated report references an external asset")
    _, summary = load_summary(results)
    binary = (summary.get("host") or {}).get("rust_binary")
    if binary and str(binary) in html:
        raise ValueError("generated report contains a local binary path")
    return html


def _atomic_write_text(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, temp_name = tempfile.mkstemp(
        prefix=path.name + ".",
        suffix=".tmp",
        dir=path.parent,
    )
    temp_path = Path(temp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(text)
        os.replace(temp_path, path)
    except Exception:
        try:
            temp_path.unlink()
        except OSError:
            pass
        raise


def write_hub(site: Path) -> Path:
    items = []
    for slug, label in PLATFORMS:
        name = escape(label)
        if (site / slug / "index.html").is_file():
            items.append(
                f'<li><a class="report" href="./{slug}/">'
                f'<span class="name">{name}</span>'
                '<span class="status">Latest report</span></a></li>'
            )
        else:
            items.append(
                f'<li><div class="report pending">'
                f'<span class="name">{name}</span>'
                '<span class="status">Pending</span></div></li>'
            )

    html = f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>ACT-R benchmark reports</title>
<style>
{HUB_CSS}
</style>
</head>
<body>
<main>
<h1>ACT-R benchmark reports</h1>
<p class="intro">Latest engine comparison for each platform. Absolute timings are
machine-specific; compare engines within a report rather than absolute times
across platforms.</p>
<ul class="reports">
{"\n".join(items)}
</ul>
</main>
</body>
</html>
"""
    path = site / "index.html"
    _atomic_write_text(path, html)
    return path


def publish(platform: str, results: Path, site: Path) -> tuple[Path, Path]:
    results = results.resolve()
    site = site.resolve()
    _, summary = load_summary(results)
    validate_summary(summary, platform)
    html = render_report(results)
    target = site / platform / "index.html"
    _atomic_write_text(target, html)
    hub = write_hub(site)
    return target, hub


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("--platform", choices=[slug for slug, _ in PLATFORMS])
    parser.add_argument("--results", type=Path, help="result directory or summary.json")
    parser.add_argument("--site", type=Path, default=DEFAULT_SITE)
    parser.add_argument(
        "--refresh-hub",
        action="store_true",
        help="only regenerate benchmarking/published_benchmarks/index.html",
    )
    args = parser.parse_args(argv)

    if args.refresh_hub:
        if args.platform or args.results:
            parser.error("--refresh-hub cannot be combined with --platform/--results")
        try:
            hub = write_hub(args.site.resolve())
        except Exception as exc:
            print(f"publish: {exc}", file=sys.stderr)
            return 1
        print(f"hub: {hub}")
        return 0

    if not args.platform or not args.results:
        parser.error("--platform and --results are required")

    try:
        report, hub = publish(args.platform, args.results, args.site)
    except Exception as exc:
        print(f"publish: {exc}", file=sys.stderr)
        return 1
    print(f"report: {report}")
    print(f"hub:    {hub}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
