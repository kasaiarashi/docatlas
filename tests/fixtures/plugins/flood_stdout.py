import json
import sys

req = json.load(sys.stdin)
total = int(req.get("options", {}).get("bytes", "1048576"))
chunk = b"A" * 8192
written = 0
try:
    while written < total:
        n = min(len(chunk), total - written)
        sys.stdout.buffer.write(chunk[:n])
        sys.stdout.buffer.flush()
        written += n
except BrokenPipeError:
    pass
