import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "actr7.x" / "tutorial" / "python"))

import actr

MODEL = ROOT / "rust_actr7" / "fixtures" / "differential" / "models" / "probe-blending-order.lisp"


def trace(line):
    print("TRACE", line.rstrip())


actr.load_act_r_model(str(MODEL))
actr.reset()
actr.add_command("probe-blending-trace", trace)
actr.monitor_command("model-trace", "probe-blending-trace")
actr.set_parameter_value(":v", True)
actr.run(1)
print("VALUE", actr.buffer_slot_value("goal", "result"))
print("TIME", actr.get_time())
actr.remove_command_monitor("model-trace", "probe-blending-trace")
actr.remove_command("probe-blending-trace")
