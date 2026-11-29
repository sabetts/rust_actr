import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "actr7.x" / "tutorial" / "python"))

import actr

MODEL = ROOT / "rust_actr7" / "fixtures" / "differential" / "models" / "probe-mouse-click.lisp"


def clicked(target):
    print("CLICK", target, actr.get_time())


actr.load_act_r_model(str(MODEL))
actr.reset()
actr.add_command("probe-mouse-clicked", clicked)
window = actr.open_exp_window("probe mouse click", visible=False)
actr.add_button_to_exp_window(
    window,
    "B",
    x=5,
    y=23,
    action=["probe-mouse-clicked", "b"],
)
actr.install_device(window)
actr.start_hand_at_mouse()
actr.run(5)
actr.remove_command("probe-mouse-clicked")
print("TIME", actr.get_time())
