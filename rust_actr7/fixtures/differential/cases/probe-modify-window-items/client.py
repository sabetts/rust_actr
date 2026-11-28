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


def modify_text(item, options):
    return actr.current_connection.evaluate_single(
        "modify-text-for-exp-window", item, options
    )


def modify_button(item, options):
    return actr.current_connection.evaluate_single(
        "modify-button-for-exp-window", item, options
    )


actr.load_act_r_model(str(MODEL))
actr.reset()
window = actr.open_exp_window("probe modify window items", visible=False)
actr.install_device(window)

text = actr.add_text_to_exp_window(window, "A", x=75, y=100)
button = actr.add_button_to_exp_window(
    window, text="Go", x=75, y=150, width=60, height=18, color="gray"
)
line = actr.add_line_to_exp_window(window, [20, 20], [60, 50], "red")
actr.run(0.05)
show("BEFORE")

modify_text(
    text,
    [
        ["text", "B"],
        ["x", 90],
        ["y", 110],
        ["color", "blue"],
        ["font-size", 14],
    ],
)
modify_button(
    button,
    [
        ["x", 80],
        ["y", 160],
        ["width", 80],
        ["height", 24],
        ["color", "green"],
        ["action", "close-exp-window"],
    ],
)
actr.modify_line_for_exp_window(line, [70, 30], [110, 60], "blue")
actr.run(0.05)
show("AFTER")

modify_text(text, [["text", "Wide"]])
actr.run(0.05)
show("AFTER-WIDE")
print("TIME", actr.get_time())
