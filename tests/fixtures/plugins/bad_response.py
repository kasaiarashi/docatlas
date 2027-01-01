import json
import sys


def make_symbol(fpath, **overrides):
    sym = {
        "id": "Demo.Thing",
        "kind": "class",
        "name": "Thing",
        "qualified_name": "Demo.Thing",
        "source": {"file": fpath, "line": 1},
        "signature": "class Thing",
    }
    sym.update(overrides)
    return sym


def main():
    req = json.load(sys.stdin)
    mode = req.get("options", {}).get("mode", "invalid_json")
    files = req.get("files", [])
    fpath = files[0]["path"] if files else "src/a.demo"

    if mode == "invalid_json":
        sys.stdout.write("{not valid json")
        return
    if mode == "bom_json":
        sys.stdout.buffer.write(b"\xef\xbb\xbf" + b'{"protocol_version": 1, "symbols": []}')
        return
    if mode == "bad_protocol_version":
        json.dump({"protocol_version": 99, "symbols": []}, sys.stdout)
        return
    if mode == "unknown_kind":
        json.dump(
            {"protocol_version": 1, "symbols": [make_symbol(fpath, kind="spaceship")]},
            sys.stdout,
        )
        return
    if mode == "unknown_audience":
        json.dump(
            {"protocol_version": 1, "symbols": [make_symbol(fpath, audience="top_secret")]},
            sys.stdout,
        )
        return
    if mode == "bad_id_empty":
        json.dump(
            {"protocol_version": 1, "symbols": [make_symbol(fpath, id="")]},
            sys.stdout,
        )
        return
    if mode == "bad_id_newline":
        json.dump(
            {"protocol_version": 1, "symbols": [make_symbol(fpath, id="Demo\nThing")]},
            sys.stdout,
        )
        return
    if mode == "bad_id_comment":
        json.dump(
            {"protocol_version": 1, "symbols": [make_symbol(fpath, id="Demo-->Thing")]},
            sys.stdout,
        )
        return
    if mode == "unknown_file":
        json.dump(
            {
                "protocol_version": 1,
                "symbols": [
                    make_symbol(fpath, source={"file": "not/in/request.demo", "line": 3})
                ],
            },
            sys.stdout,
        )
        return
    if mode == "unknown_response_file":
        json.dump(
            {
                "protocol_version": 1,
                "files": [{"path": "not/in/request.demo", "imports": [{"target": "x"}]}],
                "symbols": [],
            },
            sys.stdout,
        )
        return
    if mode == "error_diagnostic":
        json.dump(
            {
                "protocol_version": 1,
                "symbols": [make_symbol(fpath)],
                "diagnostics": [
                    {
                        "severity": "error",
                        "file": fpath,
                        "line": 9,
                        "message": "broken asset header",
                    }
                ],
            },
            sys.stdout,
        )
        return

    sys.stderr.write(f"unknown mode {mode}\n")
    sys.exit(2)


if __name__ == "__main__":
    main()
