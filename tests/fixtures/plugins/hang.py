import json
import os
import sys
import time

req = json.load(sys.stdin)
pid_file = req.get("options", {}).get("pid_file")
if pid_file:
    with open(pid_file, "w", encoding="utf-8") as fh:
        fh.write(str(os.getpid()))
        fh.flush()

time.sleep(60)
