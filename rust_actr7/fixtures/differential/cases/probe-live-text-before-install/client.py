import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "actr7.x" / "tutorial" / "python"))

import actr

MODEL = ROOT / "actr7.x" / "tutorial" / "unit1" / "count.lisp"

actr.load_act_r_model(str(MODEL))
actr.reset()
window = actr.open_exp_window("probe live text before install", visible=False)
for text, x in (("A", 150), ("B", 75), ("C", 225), ("D", 125)):
    actr.add_text_to_exp_window(window, text, x=x, y=100)
actr.install_device(window)
actr.run(0.05)

visicon = actr.no_output("printed-visicon")
rows = []
for line in str(visicon).splitlines():
    parts = line.split()
    if "TEXT" in parts:
        rows.append((parts[0], " ".join(parts[1:])))
for name, rest in sorted(rows):
    print("FEATURE", name, rest)
print("COUNT", len(rows))
print("TIME", actr.get_time())
