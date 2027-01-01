import json
import sys
import threading

TWO_MIB = 2 * 1024 * 1024


def main():
    stdin_holder = {}
    errors = []

    def read_stdin():
        try:
            raw = sys.stdin.buffer.read()
            stdin_holder["len"] = len(raw)
            stdin_holder["req"] = json.loads(raw.decode("utf-8"))
        except Exception as exc:
            errors.append(exc)

    def write_stderr():
        try:
            chunk = b"E" * 8191 + b"\n"
            written = 0
            while written < TWO_MIB:
                sys.stderr.buffer.write(chunk)
                written += len(chunk)
            sys.stderr.buffer.flush()
        except Exception as exc:
            errors.append(exc)

    t_in = threading.Thread(target=read_stdin)
    t_err = threading.Thread(target=write_stderr)
    t_in.start()
    t_err.start()

    # Stream >2 MiB of valid JSON (an ignored unknown key) to stdout while stdin & stderr are active.
    sys.stdout.buffer.write(b'{"protocol_version":1,"padding":"')
    pad_chunk = b"P" * 8192
    written = 0
    while written < TWO_MIB:
        sys.stdout.buffer.write(pad_chunk)
        written += len(pad_chunk)
    sys.stdout.buffer.write(b'","symbols":[')
    sys.stdout.buffer.flush()

    t_in.join()
    t_err.join()

    if errors:
        sys.stderr.write(f"big_io errors: {errors}\n")
        sys.exit(2)

    req = stdin_holder["req"]
    stdin_len = stdin_holder["len"]
    if stdin_len < TWO_MIB:
        sys.stderr.write(f"expected >= 2 MiB on stdin, got {stdin_len}\n")
        sys.exit(2)

    fpath = req["files"][0]["path"]
    sym = {
        "id": "Big.Echo()",
        "kind": "function",
        "name": "Echo",
        "qualified_name": "Big.Echo",
        "source": {"file": fpath, "line": 1},
        "signature": "fn Big.Echo()",
        "comment": f"Received {stdin_len} bytes on stdin.",
    }
    sys.stdout.buffer.write(json.dumps(sym).encode("utf-8"))
    sys.stdout.buffer.write(b"]}")
    sys.stdout.buffer.flush()


if __name__ == "__main__":
    main()
