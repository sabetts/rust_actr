import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "actr7.x" / "tutorial" / "python"))

import actr

MODEL = ROOT / "rust_actr7" / "fixtures" / "differential" / "models" / "probe-scheduled-window.lisp"


def clear_window():
    print("CLEAR", actr.get_time())
    actr.clear_exp_window()


actr.load_act_r_model(str(MODEL))
actr.reset()
window = actr.open_exp_window("probe scheduled window", visible=False)
actr.add_text_to_exp_window(window, "A", x=100, y=100)
actr.install_device(window)
actr.add_command("probe-scheduled-clear", clear_window)
print("BEFORE", actr.get_time())
actr.schedule_event_relative(
    150,
    "probe-scheduled-clear",
    params=[],
    time_in_ms=True,
)
actr.run(0.4)
print("AFTER", actr.get_time())
actr.remove_command("probe-scheduled-clear")
