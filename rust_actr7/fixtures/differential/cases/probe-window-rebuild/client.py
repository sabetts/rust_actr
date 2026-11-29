import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "actr7.x" / "tutorial" / "python"))

import actr

MODEL = ROOT / "rust_actr7" / "fixtures" / "differential" / "models" / "probe-window-rebuild.lisp"


def trace(line):
    print("TRACE", line.rstrip())


actr.load_act_r_model(str(MODEL))
actr.reset()
actr.add_command("probe-window-rebuild-trace", trace)
actr.monitor_command("model-trace", "probe-window-rebuild-trace")
actr.set_parameter_value(":v", True)

window = actr.open_exp_window("probe window rebuild", visible=False)
actr.add_text_to_exp_window(window, "A", x=100, y=100)
actr.install_device(window)
actr.run(0.2)

print("CLEAR", actr.get_time())
actr.clear_exp_window(window)
actr.add_text_to_exp_window(window, "B", x=100, y=100)
actr.goal_focus(["isa", "probe-goal", "state", "start"])
actr.run(0.2)
print("TIME", actr.get_time())

actr.remove_command_monitor("model-trace", "probe-window-rebuild-trace")
actr.remove_command("probe-window-rebuild-trace")
