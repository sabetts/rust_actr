import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "actr7.x" / "tutorial" / "python"))

import actr

MODEL = ROOT / "rust_actr7" / "fixtures" / "differential" / "models" / "probe-scheduled-output.lisp"


def trace(line):
    print("TRACE", line.rstrip())


def scheduled():
    print("SCHEDULED", actr.get_time())


actr.load_act_r_model(str(MODEL))
actr.reset()
actr.add_command("probe-scheduled-output", scheduled)
actr.add_command("probe-scheduled-output-trace", trace)
actr.monitor_command("model-trace", "probe-scheduled-output-trace")
actr.set_parameter_value(":v", True)
actr.schedule_event_relative(
    100,
    "probe-scheduled-output",
    params=[],
    time_in_ms=True,
    output=False,
)
actr.run(0.2)
print("TIME", actr.get_time())
actr.remove_command_monitor("model-trace", "probe-scheduled-output-trace")
actr.remove_command("probe-scheduled-output-trace")
actr.remove_command("probe-scheduled-output")
