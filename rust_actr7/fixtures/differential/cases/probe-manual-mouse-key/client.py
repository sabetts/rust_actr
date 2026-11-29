import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "actr7.x" / "tutorial" / "python"))

import actr

MODEL = ROOT / "rust_actr7" / "fixtures" / "differential" / "models" / "probe-manual-mouse-key.lisp"


def trace(line):
    print("TRACE", line.rstrip())


def clicked(target):
    print("CLICK", target, actr.get_time())


def keyed(model, key):
    print("KEY", key, actr.get_time())


actr.load_act_r_model(str(MODEL))
actr.reset()
actr.add_command("probe-manual-mouse-key-trace", trace)
actr.monitor_command("model-trace", "probe-manual-mouse-key-trace")
actr.add_command("probe-manual-mouse-key-clicked", clicked)
actr.add_command("probe-manual-mouse-key-keyed", keyed)
actr.monitor_command("output-key", "probe-manual-mouse-key-keyed")
actr.set_parameter_value(":v", True)

window = actr.open_exp_window("probe manual mouse key", visible=False)
actr.add_button_to_exp_window(
    window,
    "B",
    x=5,
    y=23,
    action=["probe-manual-mouse-key-clicked", "b"],
)
actr.install_device(window)
actr.start_hand_at_mouse()
actr.run(5)
actr.remove_command_monitor("output-key", "probe-manual-mouse-key-keyed")
actr.remove_command_monitor("model-trace", "probe-manual-mouse-key-trace")
actr.remove_command("probe-manual-mouse-key-keyed")
actr.remove_command("probe-manual-mouse-key-clicked")
actr.remove_command("probe-manual-mouse-key-trace")
print("TIME", actr.get_time())
