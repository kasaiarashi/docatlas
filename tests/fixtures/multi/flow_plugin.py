"""Test plugin: one symbol for each .flow file (plugin protocol 1)."""

import json
import os
import sys


def symbol(entry):
    path = entry["path"]
    with open(path, encoding="utf-8") as handle:
        graph = json.load(handle)
    name = os.path.splitext(os.path.basename(entry["header"]))[0]
    qualified = f"{entry['module']}.{name}"
    source = {"file": path, "line": 1}

    def member(kind, short, signature):
        full = f"{qualified}.{short}"
        return {"id": full, "kind": kind, "name": short, "qualified_name": full,
                "source": source, "signature": signature}

    members = [member("property", v["name"], f"{v['name']}: {v['type']}") for v in graph["variables"]]
    members += [member("event", e, f"event {e}") for e in graph["events"]]
    return {"id": qualified, "kind": "other", "kind_label": "flow graph", "name": name,
            "qualified_name": qualified, "source": source, "signature": f"graph {name}",
            "comment": "Starts on an event.", "members": members}


if sys.argv[1] == "describe":
    json.dump({"protocol_versions": [1], "name": "flow-graph", "languages": ["flow-graph"]}, sys.stdout)
else:
    request = json.load(sys.stdin)
    json.dump({"protocol_version": 1, "symbols": [symbol(f) for f in request["files"]]}, sys.stdout)
