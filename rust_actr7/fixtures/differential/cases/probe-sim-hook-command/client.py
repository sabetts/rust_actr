import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "actr7.x" / "tutorial" / "python"))

import actr

HELPER = ROOT / "rust_actr7" / "fixtures" / "differential" / "models" / "probe-sim-hook-command-helpers.lisp"
MODEL = ROOT / "rust_actr7" / "fixtures" / "differential" / "models" / "probe-sim-hook-command.lisp"

actr.load_act_r_code(str(HELPER))
actr.load_act_r_model(str(MODEL))
actr.reset()
actr.run(1)
print("FOUND", actr.buffer_slot_value("goal", "found"))
print("TIME", actr.get_time())
