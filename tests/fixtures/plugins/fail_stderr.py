import json
import sys

# Write valid-looking JSON to stdout to confirm docatlas ignores stdout on non-zero exit.
json.dump({"protocol_version": 1, "symbols": []}, sys.stdout)
sys.stdout.flush()

for i in range(1, 30):
    sys.stderr.write(f"trace line {i}\n")
sys.stderr.write("fatal: syntax explosion in parser\n")
sys.stderr.flush()
sys.exit(7)
