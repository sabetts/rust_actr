import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "actr7.x" / "tutorial" / "python"))

import actr

MODEL = ROOT / "actr7.x" / "tutorial" / "unit1" / "count.lisp"


def add(*items):
    return actr.add_items_to_exp_window(window, *items)


def show(label):
    actr.run(0.01)
    print(label)
    visicon = actr.no_output("printed-visicon")
    rows = []
    for line in str(visicon).splitlines():
        parts = line.split()
        if any(kind in parts for kind in ("TEXT", "OVAL")):
            rows.append((parts[0], " ".join(parts[1:])))
    for name, rest in sorted(rows):
        print("FEATURE", name, rest)
    print("COUNT", len(rows))


actr.load_act_r_model(str(MODEL))
actr.reset()
window = actr.open_exp_window("probe window add validation", visible=False)
actr.install_device(window)
text = actr.create_text_for_exp_window if hasattr(actr, "create_text_for_exp_window") else None
if text is None:
    text = actr.current_connection.evaluate_single(
        "create-text-for-exp-window", window, "A", [["x", 75], ["y", 100]]
    )
else:
    text = text(window, "A", x=75, y=100)
button = actr.current_connection.evaluate_single(
    "create-button-for-exp-window",
    window,
    [["text", "Go"], ["x", 75], ["y", 150], ["width", 60], ["height", 18]],
)

print("FIRST", add(text))
print("DUPLICATE", add(text))
print("INVALID", add(button, "BOGUS"))
show("AFTER-INVALID")
print("EXISTING", add(button, text))
show("AFTER-EXISTING")
print("SECOND", add(button))
show("AFTER-SECOND")
