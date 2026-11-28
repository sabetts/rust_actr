import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "actr7.x" / "tutorial" / "python"))

import actr

MODEL = ROOT / "actr7.x" / "tutorial" / "unit1" / "count.lisp"


def show(label):
    print(label)
    visicon = actr.no_output("printed-visicon")
    rows = []
    for line in str(visicon).splitlines():
        parts = line.split()
        if any(kind in parts for kind in ("TEXT", "OVAL", "LINE")):
            rows.append((parts[0], " ".join(parts[1:])))
    for name, rest in sorted(rows):
        print("FEATURE", name, rest)
    print("COUNT", len(rows))


actr.load_act_r_model(str(MODEL))
actr.reset()
window = actr.open_exp_window("probe create window items", visible=False)
actr.install_device(window)

text = actr.current_connection.evaluate_single(
    "create-text-for-exp-window",
    window,
    "Z",
    [["x", 75], ["y", 100]],
)
button = actr.current_connection.evaluate_single(
    "create-button-for-exp-window",
    window,
    [["text", "Go"], ["x", 75], ["y", 150]],
)
line = actr.current_connection.evaluate_single(
    "create-line-for-exp-window",
    window,
    [20, 20],
    [60, 50],
    "red",
)
show("BEFORE-ADD")

print("ADDED", actr.add_items_to_exp_window(window, text, button, line))
actr.run(0.05)
show("AFTER-ADD")
print("TIME", actr.get_time())
