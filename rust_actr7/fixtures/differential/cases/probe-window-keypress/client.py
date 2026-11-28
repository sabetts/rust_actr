import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "actr7.x" / "tutorial" / "python"))

import actr

MODEL = ROOT / "rust_actr7" / "fixtures" / "differential" / "models" / "probe-window-keypress.lisp"


def on_key(model, key):
    print("KEY", key, actr.get_time())
    actr.clear_exp_window()


actr.load_act_r_model(str(MODEL))
actr.reset()
window = actr.open_exp_window("probe window keypress", visible=False)
actr.add_text_to_exp_window(window, "A", x=100, y=100)
actr.install_device(window)
actr.add_command("probe-window-key", on_key)
actr.monitor_command("output-key", "probe-window-key")
actr.run(2)
actr.remove_command_monitor("output-key", "probe-window-key")
actr.remove_command("probe-window-key")
print("DONE", actr.get_time())
