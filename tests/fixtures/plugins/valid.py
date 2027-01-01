import json
import sys


def parse_params(raw):
    raw = raw.strip()
    if not raw:
        return [], []
    params = []
    types = []
    for part in raw.split(","):
        part = part.strip()
        if not part:
            continue
        if ":" in part:
            name, ty = [x.strip() for x in part.split(":", 1)]
        else:
            name, ty = part, "_"
        params.append({"name": name, "type": ty})
        types.append(ty)
    return params, types


def main():
    if len(sys.argv) < 2:
        sys.stderr.write("missing subcommand\n")
        sys.exit(2)
    if sys.argv[1] == "describe":
        json.dump(
            {"protocol_versions": [1], "name": "test-valid", "languages": ["demo"]},
            sys.stdout,
        )
        return
    if sys.argv[1] != "extract":
        sys.stderr.write(f"unexpected subcommand: {sys.argv[1]}\n")
        sys.exit(2)

    req = json.load(sys.stdin)
    if req.get("protocol_version") != 1:
        sys.exit(3)

    options = req.get("options", {})
    files = req.get("files", [])
    paths = [f["path"] for f in files]
    if paths != sorted(paths):
        sys.stderr.write(f"files not sorted by path: {paths}\n")
        sys.exit(2)

    if "log_file" in options:
        with open(options["log_file"], "a", encoding="utf-8") as log:
            log.write(",".join(paths) + "\n")

    if "stderr_msg" in options:
        sys.stderr.write(options["stderr_msg"] + "\n")
        sys.stderr.flush()

    resp_files = []
    symbols = []
    prefix = options.get("comment_prefix", "///")

    for entry in files:
        fpath = entry["path"]
        imports = []
        comment_lines = []
        pending_audience = None
        current_class = None

        with open(fpath, "r", encoding="utf-8") as fh:
            for lineno, raw_line in enumerate(fh, 1):
                line = raw_line.rstrip("\r\n")
                stripped = line.strip()
                if not stripped:
                    comment_lines = []
                    pending_audience = None
                    current_class = None
                    continue
                if stripped.startswith(prefix):
                    comment_lines.append(stripped[len(prefix) :].strip())
                    continue
                if stripped.startswith("@audience "):
                    pending_audience = stripped[len("@audience ") :].strip()
                    continue
                if stripped.startswith("import "):
                    imports.append({"target": stripped[len("import ") :].strip()})
                    continue
                if stripped.startswith("fn ") and "(" in stripped and stripped.endswith(")"):
                    current_class = None
                    head = stripped[3:]
                    qname, rest = head.split("(", 1)
                    qname = qname.strip()
                    params, types = parse_params(rest[:-1])
                    short_name = qname.rsplit(".", 1)[-1]
                    sym = {
                        "id": f"{qname}({', '.join(types)})",
                        "kind": "function",
                        "name": short_name,
                        "qualified_name": qname,
                        "source": {"file": fpath, "line": lineno},
                        "signature": stripped,
                        "parameters": params,
                        "extra_symbol_key": True,
                    }
                    if comment_lines:
                        sym["comment"] = "\n".join(comment_lines)
                    if pending_audience:
                        sym["audience"] = pending_audience
                    symbols.append(sym)
                    comment_lines = []
                    pending_audience = None
                    continue
                if stripped.startswith("class ") or stripped.startswith("graph "):
                    is_graph = stripped.startswith("graph ")
                    qname = stripped.split(" ", 1)[1].strip()
                    short_name = qname.rsplit(".", 1)[-1]
                    sym = {
                        "id": qname,
                        "kind": "other" if is_graph else "class",
                        "name": short_name,
                        "qualified_name": qname,
                        "source": {"file": fpath, "line": lineno},
                        "signature": stripped,
                        "members": [],
                    }
                    if is_graph:
                        sym["kind_label"] = "flow graph"
                    if comment_lines:
                        sym["comment"] = "\n".join(comment_lines)
                    if pending_audience:
                        sym["audience"] = pending_audience
                    symbols.append(sym)
                    current_class = sym
                    comment_lines = []
                    pending_audience = None
                    continue
                if stripped.startswith("member ") and current_class is not None:
                    mname = stripped[len("member ") :].strip()
                    mqname = f"{current_class['qualified_name']}.{mname}"
                    mem = {
                        "id": mqname,
                        "kind": "property",
                        "name": mname,
                        "qualified_name": mqname,
                        "source": {"file": fpath, "line": lineno},
                        "signature": f"{mname}: any",
                    }
                    if comment_lines:
                        mem["comment"] = "\n".join(comment_lines)
                    if pending_audience:
                        mem["audience"] = pending_audience
                    current_class["members"].append(mem)
                    comment_lines = []
                    pending_audience = None
                    continue

        if imports:
            resp_files.append({"path": fpath, "imports": imports})

    if options.get("reverse") == "true":
        symbols.reverse()

    diagnostics = []
    if "warn_diag" in options:
        diagnostics.append(
            {
                "severity": "warning",
                "file": paths[0] if paths else "",
                "line": 1,
                "message": options["warn_diag"],
            }
        )

    response = {
        "protocol_version": 1,
        "files": resp_files,
        "symbols": symbols,
        "diagnostics": diagnostics,
        "extra_top_key": "ignored",
    }
    json.dump(response, sys.stdout)


if __name__ == "__main__":
    main()
