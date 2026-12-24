//! ai-cognitive-mcp-rs — G5 MCP stdio server (JSON-RPC 2.0, newline framing).
//! Golden contract embedded from contract/python-tools.json (Python FastMCP
//! dump): tools/list + resources/list byte-identical structures, 8 tools,
//! 2 resources. stdout = JSON-RPC only; logs to stderr. Notifications (no
//! id) never answered. EOF: complete lines processed, then exit 0 — a
//! partial final line without newline is still attempted if it parses as a
//! complete JSON object, otherwise dropped (no hang, Q8).
use cognitive_core::service::CognitiveService;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

const GOLDEN: &str = include_str!("../../../contract/python-tools.json");

fn golden() -> Value {
    serde_json::from_str(GOLDEN).unwrap_or_else(|_| json!({}))
}

fn send(out: &mut impl Write, v: &Value) {
    let _ = writeln!(out, "{}", serde_json::to_string(v).unwrap_or_default());
    let _ = out.flush();
}
fn result(id: &Value, r: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":r})
}
fn error(id: &Value, code: i64, msg: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg}})
}

fn handle(svc: &mut CognitiveService, req: &Value) -> Option<Value> {
    let id = req.get("id")?;
    if id.is_null() && req.get("method").is_none() {
        return None;
    }
    let method = req["method"].as_str().unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
    Some(match method {
        "initialize" => {
            let g = golden();
            result(
                id,
                json!({
                    "protocolVersion": g["protocolVersion"],
                    "capabilities": {"tools":{},"resources":{}},
                    "serverInfo": g["serverInfo"],
                }),
            )
        }
        "ping" => result(id, json!({})),
        "tools/list" => result(id, json!({"tools": golden()["tools"]})),
        "resources/list" => result(id, json!({"resources": golden()["resources"]})),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let known = golden()["tools"]
                .as_array()
                .map(|a| a.iter().any(|t| t["name"] == name))
                .unwrap_or(false);
            if !known {
                error(id, -32602, &format!("Unknown tool: {name}"))
            } else {
                match svc.call_tool(name, &args) {
                    Ok(v) => {
                        let text = serde_json::to_string_pretty(&v).unwrap_or_default();
                        result(
                            id,
                            json!({
                                "content":[{"type":"text","text":text}],
                                "structuredContent":{"result":text},
                                "isError":false,
                            }),
                        )
                    }
                    Err(e) => result(
                        id,
                        json!({
                            "content":[{"type":"text","text":format!("Error: {e}")}],
                            "isError":true,
                        }),
                    ),
                }
            }
        }
        "resources/read" => {
            let uri = params["uri"].as_str().unwrap_or("");
            match svc.resource(uri) {
                Some(v) => result(
                    id,
                    json!({"contents":[{
                        "uri":uri,"mimeType":"text/plain",
                        "text":serde_json::to_string_pretty(&v).unwrap_or_default(),
                    }]}),
                ),
                None => error(id, -32602, &format!("Unknown resource: {uri}")),
            }
        }
        _ => error(id, -32601, &format!("Unknown method: {method}")),
    })
}

fn main() {
    let mut svc = CognitiveService::from_env();
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(req) => {
                if let Some(resp) = handle(&mut svc, &req) {
                    send(&mut out, &resp);
                }
            }
            Err(e) => {
                // Parse error only if it looks like a request attempt with id
                // unrecoverable -> JSON-RPC parse error, id null.
                send(
                    &mut out,
                    &error(&Value::Null, -32700, &format!("Parse error: {e}")),
                );
            }
        }
    }
    // EOF: drain async pushes briefly so commit backup is not lost on exit.
    let _ = svc.wait_pushes(5000);
}
