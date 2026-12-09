//! Local MCP server for coding agents (Claude Code…): Streamable HTTP on 127.0.0.1, one JSON-RPC message per POST.
//! Same tools and offers as the assistant panel. The client approves its own tool calls; sensitive actions also
//! ask the person through MCP elicitation, and are refused when the client cannot ask. Stopping WSL is never offered.

use crate::collector::State;
use crate::{ai, tools};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::hash::BuildHasher;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
const TOKEN_KEY: &str = "mcp-token";

/// session id → the client supports elicitation
static SESSIONS: LazyLock<Mutex<HashMap<String, bool>>> = LazyLock::new(Default::default);
/// elicitation request id → where its answer goes
static PENDING: LazyLock<Mutex<HashMap<String, mpsc::Sender<Value>>>> = LazyLock::new(Default::default);
/// "" when listening, else why not
pub static STATUS: LazyLock<Mutex<String>> = LazyLock::new(Default::default);

fn random_hex(n: usize) -> String {
    let mut s = String::new();
    let mut i = 0u64;
    while s.len() < n {
        // RandomState is seeded from the OS RNG
        s.push_str(&format!("{:016x}", std::collections::hash_map::RandomState::new().hash_one((i, Instant::now()))));
        i += 1;
    }
    s.truncate(n);
    s
}

/// Bearer token, kept in the Windows Credential Manager next to the AI keys.
pub fn token() -> String {
    ai::key(TOKEN_KEY).unwrap_or_else(|_| regen_token())
}

pub fn regen_token() -> String {
    let t = random_hex(48);
    let _ = ai::set_key(TOKEN_KEY, &t);
    t
}

/// Listens while enabled; follows port and on/off changes from the settings.
pub fn run(app: AppHandle) {
    std::thread::spawn(move || {
        let mut cur: Option<(u16, TcpListener)> = None;
        let mut last_try = Instant::now() - Duration::from_secs(60);
        loop {
            let (enabled, port) = {
                let st = app.state::<State>();
                let s = st.settings.read().unwrap();
                (s.mcp.enabled, s.mcp.port)
            };
            if !enabled {
                cur = None;
                *STATUS.lock().unwrap() = "off".into();
            } else if cur.as_ref().map(|c| c.0) != Some(port) && last_try.elapsed() > Duration::from_secs(5) {
                last_try = Instant::now();
                cur = match TcpListener::bind(("127.0.0.1", port)).and_then(|l| l.set_nonblocking(true).map(|_| l)) {
                    Ok(l) => {
                        *STATUS.lock().unwrap() = String::new();
                        Some((port, l))
                    }
                    Err(e) => {
                        *STATUS.lock().unwrap() = e.to_string();
                        None
                    }
                };
            }
            match &cur {
                Some((_, l)) => match l.accept() {
                    Ok((s, _)) => {
                        let app = app.clone();
                        std::thread::spawn(move || {
                            let _ = s.set_nonblocking(false);
                            handle(&app, s, port);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(80)),
                },
                None => std::thread::sleep(Duration::from_millis(500)),
            }
        }
    });
}

struct Req {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn read_req(s: &TcpStream) -> Option<Req> {
    let mut r = BufReader::new(s.try_clone().ok()?);
    let mut line = String::new();
    r.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next()?.to_string(), parts.next()?.to_string());
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).ok()? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    if len > 4 << 20 {
        return None;
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).ok()?;
    Some(Req { method, path, headers, body })
}

fn respond(s: &mut TcpStream, status: &str, extra: &[(&str, String)], body: Option<&Value>) {
    let text = body.map(|b| b.to_string()).unwrap_or_default();
    let mut head = format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n", text.len());
    if body.is_some() {
        head.push_str("Content-Type: application/json\r\n");
    }
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    let _ = s.write_all(format!("{head}\r\n{text}").as_bytes());
}

/// Only local pages and tools: blocks DNS rebinding from a browser tab.
fn local_origin(h: &HashMap<String, String>, port: u16) -> bool {
    let host_ok = h.get("host").is_none_or(|v| v == &format!("127.0.0.1:{port}") || v == &format!("localhost:{port}"));
    let origin_ok = h.get("origin").is_none_or(|o| {
        let o = o.trim_end_matches('/');
        o == "null" || ["http://127.0.0.1", "http://localhost"].iter().any(|p| o == *p || o.starts_with(&format!("{p}:")))
    });
    host_ok && origin_ok
}

/// Constant-time comparison: the token is the only lock on this port.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn handle(app: &AppHandle, mut s: TcpStream, port: u16) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    let Some(req) = read_req(&s) else { return };
    if !local_origin(&req.headers, port) {
        return respond(&mut s, "403 Forbidden", &[], None);
    }
    let auth = req.headers.get("authorization").map(String::as_str).unwrap_or("");
    if !same(auth, &format!("Bearer {}", token())) {
        return respond(&mut s, "401 Unauthorized", &[("WWW-Authenticate", "Bearer".into())], None);
    }
    if req.path.split('?').next() != Some("/mcp") {
        return respond(&mut s, "404 Not Found", &[], None);
    }
    match req.method.as_str() {
        "POST" => {}
        "DELETE" => {
            if let Some(sid) = req.headers.get("mcp-session-id") {
                SESSIONS.lock().unwrap().remove(sid);
            }
            return respond(&mut s, "200 OK", &[], None);
        }
        // no server-initiated stream: requests to the client travel on the POST that needs them
        _ => return respond(&mut s, "405 Method Not Allowed", &[("Allow", "POST, DELETE".into())], None),
    }
    let Ok(msg) = serde_json::from_slice::<Value>(&req.body) else {
        return respond(&mut s, "400 Bad Request", &[], Some(&json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "parse error" } })));
    };
    // a response from the client: the answer to one of our elicitations
    if msg.get("method").is_none() {
        let id = msg["id"].as_str().map(String::from).unwrap_or_else(|| msg["id"].to_string());
        if let Some(tx) = PENDING.lock().unwrap().remove(&id) {
            let _ = tx.send(msg);
        }
        return respond(&mut s, "202 Accepted", &[], None);
    }
    let Some(id) = msg.get("id").cloned() else {
        return respond(&mut s, "202 Accepted", &[], None); // notification
    };
    let sid = req.headers.get("mcp-session-id").cloned();
    let method = msg["method"].as_str().unwrap_or("");
    let params = &msg["params"];
    let ok = |r: Value| json!({ "jsonrpc": "2.0", "id": id, "result": r });
    match method {
        "initialize" => {
            let sid = random_hex(32);
            SESSIONS.lock().unwrap().insert(sid.clone(), params["capabilities"].get("elicitation").is_some());
            let asked = params["protocolVersion"].as_str().unwrap_or("");
            let version = if PROTOCOLS.contains(&asked) { asked } else { PROTOCOLS[0] };
            let r = ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "devres", "title": "DevRes", "version": app.package_info().version.to_string() },
                "instructions": "DevRes sees RAM and disk usage of this Windows PC, its WSL distros and Docker. Call list_cleanups for a quick check \
                    of what can be freed (old dev caches, unused Docker images, WSL cache), then execute_actions with the ids worth running. \
                    Sensitive actions ask the user for confirmation; stopping WSL is only possible from the DevRes window.",
            }));
            respond(&mut s, "200 OK", &[("Mcp-Session-Id", sid)], Some(&r));
        }
        "ping" => respond(&mut s, "200 OK", &[], Some(&ok(json!({})))),
        "tools/list" => {
            let actions = app.state::<State>().settings.read().unwrap().mcp.actions;
            respond(&mut s, "200 OK", &[], Some(&ok(json!({ "tools": tool_list(actions) }))));
        }
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            if name == "execute_actions" {
                let elicit = sid.and_then(|s| SESSIONS.lock().unwrap().get(&s).copied()).unwrap_or(false);
                execute(app, s, id, &args, elicit);
            } else {
                let r = call_read_tool(&app.state::<State>(), name, &args);
                respond(&mut s, "200 OK", &[], Some(&ok(r)));
            }
        }
        _ => respond(&mut s, "200 OK", &[], Some(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("unknown method {method}") } }))),
    }
}

fn tool_list(actions: bool) -> Vec<Value> {
    let mut out: Vec<Value> = ai::tool_defs()
        .into_iter()
        .filter(|(n, _, _)| *n != "propose_plan")
        .map(|(n, d, sc)| json!({ "name": n, "description": d, "inputSchema": sc, "annotations": { "readOnlyHint": true } }))
        .collect();
    if actions {
        out.push(json!({
            "name": "execute_actions",
            "description": "Runs DevRes suggestions by id (ids from list_cleanups, list_processes, find_dev_caches or find_duplicates). Caches and unused \
                Docker images are freed right away; deleting a Docker volume or a duplicate file asks the user first; stopping or compacting \
                WSL is refused here. Returns what was freed.",
            "inputSchema": { "type": "object", "required": ["ids"], "additionalProperties": false,
                "properties": { "ids": { "type": "array", "items": { "type": "string" } } } },
            "annotations": { "destructiveHint": true },
        }));
    }
    out
}

fn text_result(v: &Value, error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": v.as_str().map(String::from).unwrap_or_else(|| serde_json::to_string_pretty(v).unwrap()) }], "isError": error })
}

fn call_read_tool(st: &State, name: &str, a: &Value) -> Value {
    let r = match name {
        "overview" => Ok(tools::overview(st)),
        "list_cleanups" => Ok(tools::list_cleanups(st)),
        "list_processes" => Ok(tools::list_processes(st, a["min_mb"].as_u64().unwrap_or(150))),
        "find_dev_caches" => Ok(tools::find_dev_caches(st, a["min_idle_days"].as_i64().unwrap_or(30), a["distro"].as_str())),
        "find_duplicates" => tools::find_duplicates(st, a["folder"].as_str(), a["min_mb"].as_u64().unwrap_or(10)),
        n => Err(format!("unknown tool {n}")),
    };
    match r {
        Ok(v) => text_result(&v, false),
        Err(e) => text_result(&json!(e), true),
    }
}

fn sse(s: &mut TcpStream, msg: &Value) -> std::io::Result<()> {
    s.write_all(format!("event: message\ndata: {msg}\n\n").as_bytes())?;
    s.flush()
}

/// Splits the ids by policy, asks the person for the sensitive ones (elicitation on an SSE stream), runs the rest.
fn execute(app: &AppHandle, mut s: TcpStream, id: Value, args: &Value, elicit: bool) {
    let st = app.state::<State>();
    let (cfg, actions) = {
        let set = st.settings.read().unwrap();
        (set.ai.clone(), set.mcp.actions)
    };
    let ok = |r: Value| json!({ "jsonrpc": "2.0", "id": id, "result": r });
    if !actions {
        return respond(&mut s, "200 OK", &[], Some(&ok(text_result(&json!("actions are turned off in DevRes (Settings → MCP)"), true))));
    }
    let ids: Vec<String> = args["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
    let mut results = Vec::new();
    let mut run = Vec::new();
    let mut ask = Vec::new();
    for i in ids {
        match tools::offer(&st, &i) {
            None => results.push(json!({ "id": i, "ok": false, "error": "unknown or expired suggestion: list it again" })),
            Some(o) => match tools::mcp_policy(&cfg, &o["action"]) {
                tools::McpPolicy::Forbid(why) => results.push(json!({ "id": i, "label": o["label"], "ok": false, "error": why })),
                tools::McpPolicy::Elicit if !elicit => results.push(json!({ "id": i, "label": o["label"], "ok": false,
                    "error": "sensitive: needs the user's confirmation and this client does not support MCP elicitation; do it from the DevRes window" })),
                tools::McpPolicy::Elicit => ask.push(o),
                tools::McpPolicy::Allow => run.push(i),
            },
        }
    }
    let mut streaming = false;
    if !ask.is_empty() {
        streaming = true;
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n");
        let eid = format!("devres-elicit-{}", random_hex(12));
        let (tx, rx) = mpsc::channel();
        PENDING.lock().unwrap().insert(eid.clone(), tx);
        let list: Vec<String> = ask.iter().map(|o| format!("• {} ({})", o["label"].as_str().unwrap_or(""), crate::ai::human_bytes(o["gain"].as_u64().unwrap_or(0)))).collect();
        let req = json!({
            "jsonrpc": "2.0", "id": eid, "method": "elicitation/create",
            "params": {
                "message": format!("DevRes: these actions delete data for good (or send files to the Recycle Bin). Run them?\n{}", list.join("\n")),
                "requestedSchema": { "type": "object", "required": ["confirm"], "properties": {
                    "confirm": { "type": "boolean", "title": "Run these actions", "description": "Data in them is lost", "default": false } } },
            },
        });
        let answer = sse(&mut s, &req).ok().and_then(|_| rx.recv_timeout(Duration::from_secs(600)).ok());
        PENDING.lock().unwrap().remove(&eid);
        let yes = answer.as_ref().is_some_and(|a| a["result"]["action"] == "accept" && a["result"]["content"]["confirm"] == true);
        for o in ask {
            let i = o["id"].as_str().unwrap_or("").to_string();
            if yes {
                run.push(i);
            } else {
                results.push(json!({ "id": i, "label": o["label"], "ok": false, "error": "declined by the user" }));
            }
        }
    }
    // policy was checked above: run as decided
    results.extend(tools::run_offers(&st, &run, "mcp", |_| Ok(())));
    if results.iter().any(|r| r["ok"] == true) {
        let _ = app.emit("journal", ());
    }
    let any_ok = results.iter().any(|r| r["ok"] == true);
    let body = ok(text_result(&json!({ "results": results }), !any_ok && !results.is_empty()));
    if streaming {
        let _ = sse(&mut s, &body);
    } else {
        respond(&mut s, "200 OK", &[], Some(&body));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_and_token_checks() {
        let h = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
        assert!(local_origin(&h(&[("host", "127.0.0.1:28417")]), 28417));
        assert!(local_origin(&h(&[("host", "localhost:28417"), ("origin", "http://localhost:5173")]), 28417));
        assert!(!local_origin(&h(&[("host", "evil.example:28417")]), 28417));
        assert!(!local_origin(&h(&[("host", "127.0.0.1:28417"), ("origin", "https://evil.example")]), 28417));
        assert!(!local_origin(&h(&[("host", "127.0.0.1:28417"), ("origin", "http://localhost.evil.example")]), 28417));
        assert!(same("Bearer abc", "Bearer abc") && !same("Bearer abc", "Bearer abd") && !same("Bearer ab", "Bearer abc"));
        assert_eq!(random_hex(48).len(), 48);
        assert_ne!(random_hex(32), random_hex(32));
    }

    #[test]
    fn read_only_without_actions() {
        assert!(tool_list(false).iter().all(|t| t["name"] != "execute_actions" && t["name"] != "propose_plan"));
        assert!(tool_list(true).iter().any(|t| t["name"] == "execute_actions"));
    }
}
