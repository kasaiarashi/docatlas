//! Minimal MCP server over stdio (newline-delimited JSON-RPC 2.0).
//! The graph reloads on each tool call, so edited files show up without a restart.

use crate::graph::Graph;
use crate::render;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::Path;

fn tools() -> Value {
    json!([
        {"name": "graph_map", "description": "List every node: id | title | when to read it. Cheapest overview.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "graph_search", "description": "Find the nodes and sections relevant to a task. Returns ids and section slugs, not content.",
         "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}, "limit": {"type": "integer"}}, "required": ["query"]}},
        {"name": "graph_get", "description": "Read a node outline (id), one section (id#slug), or the whole body (full=true). Prefer sections.",
         "inputSchema": {"type": "object", "properties": {"target": {"type": "string"}, "full": {"type": "boolean"}}, "required": ["target"]}},
        {"name": "graph_links", "description": "Show what a node links to and what links to it.",
         "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}}
    ])
}

fn call(root: &Path, name: &str, a: &Value) -> Result<String, String> {
    let g = Graph::load(root)?;
    let s = |k: &str| {
        a.get(k)
            .and_then(|v| v.as_str())
            .ok_or(format!("missing argument: {k}"))
    };
    match name {
        "graph_map" => Ok(render::map(&g)),
        "graph_search" => {
            let n = a.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
            Ok(render::search_text(&g, s("query")?, n))
        }
        "graph_get" => render::get(
            &g,
            s("target")?,
            a.get("full").and_then(|v| v.as_bool()).unwrap_or(false),
        ),
        "graph_links" => render::links(&g, s("id")?),
        _ => Err(format!("unknown tool: {name}")),
    }
}

pub fn serve(root: &Path) {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = req.get("id").cloned() else {
            continue;
        }; // notification: no reply
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let result = match method {
            "initialize" => json!({
                "protocolVersion": req["params"]["protocolVersion"].as_str().unwrap_or("2024-11-05"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "docatlas", "version": env!("CARGO_PKG_VERSION")}
            }),
            "ping" => json!({}),
            "tools/list" => json!({"tools": tools()}),
            "tools/call" => {
                let p = &req["params"];
                let name = p["name"].as_str().unwrap_or("");
                match call(root, name, &p["arguments"]) {
                    Ok(t) => json!({"content": [{"type": "text", "text": t}], "isError": false}),
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                }
            }
            _ => {
                let err = json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}});
                let _ = writeln!(out, "{err}");
                let _ = out.flush();
                continue;
            }
        };
        let _ = writeln!(
            out,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "result": result})
        );
        let _ = out.flush();
    }
}
