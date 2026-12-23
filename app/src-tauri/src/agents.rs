//! The coding agents the assistant can run, each through its own JSON-lines protocol (ported from Hubkeep):
//! Claude Code (`claude -p`, stream-json), Codex (`codex app-server`) and Antigravity (`agy acp`, Agent Client Protocol).
//! Everything here only translates messages, to and from one common form; `ai` runs the processes.
use crate::candidates::parse_rfc3339;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

pub const AGENTS: &[&str] = &["claude", "codex", "antigravity"];
/// Name of Atlas's own tools for the agent.
pub const MCP: &str = "atlas";
const MAX_OUTPUT: usize = 20_000;

/// Program to run in WSL.
pub fn program(agent: &str) -> &'static str {
    match agent {
        "codex" => "codex",
        "antigravity" => "agy",
        _ => "claude",
    }
}

#[derive(Clone, Default)]
pub struct Start {
    pub agent: String,
    pub cwd: String,
    pub session: String, // the agent's own id of the conversation; empty = not started yet (Claude's is chosen by us)
    pub resume: bool,
    pub model: String, // empty = the agent's default
    pub effort: String,
    pub access: String, // ask | auto | full
    pub system: String, // instructions added to the agent's own
    pub mcp: (String, Vec<String>), // program and arguments of Atlas's own tools
    pub probe: bool,  // only ask for the models and the limits, no conversation
}

/// The agent cannot go on before the user answers.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Ask {
    pub id: String,
    pub kind: &'static str, // permission | question | plan
    pub act: &'static str,  // edit | command | other
    pub tool: String,
    pub detail: String, // command, plan, address…
    pub paths: Vec<String>, // files to be changed
    pub questions: Value,
    #[serde(skip)]
    pub raw: Value, // the request, needed to answer
}

#[derive(Default, Debug, serde::Deserialize)]
pub struct Answer {
    pub allow: bool,
    #[serde(default)]
    pub always: bool,
    /// ids picked in a list of Atlas actions
    #[serde(default)]
    pub ids: Vec<String>,
    #[serde(default)]
    pub answers: Map<String, Value>, // question -> chosen labels or free text
}

#[derive(Debug)]
pub enum Out {
    Write(Value),
    Ready,
    Session(String),
    Busy,
    /// Something to show; `data` completes what is already known under the same key.
    Entry { key: String, kind: &'static str, data: Value },
    Delta { key: String, kind: &'static str, text: String },
    Ask(Ask),
    Answered(String), // no longer waits for an answer
    Context(i64, Option<i64>), // used, window
    Models(Value),
    Limits(Value),
    Defaults(Value), // model and effort used when none is chosen
    Done(Option<String>), // end of the turn, with the error if it failed
}

pub struct Proto {
    pub start: Start,
    next: u64,
    waiting: HashMap<u64, &'static str>, // our requests by id
    turn: String,
    turns: u64,
    interrupted: bool,
    error: Option<String>,
    model: String,
    message: String,                              // Claude: message being streamed
    blocks: Vec<(u64, String, &'static str, bool)>, // its blocks: index, key, kind, complete
    changes: HashMap<String, Value>,              // Codex: file changes by item, an approval only names the item
    part: u64,                                    // Antigravity: text after an action is another paragraph
    salt: String,                                 // Antigravity numbers its messages from the start again
}

fn clip(s: &str) -> String {
    if s.len() <= MAX_OUTPUT {
        return s.to_string();
    }
    let end = (0..=MAX_OUTPUT).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0);
    format!("{}\n…", &s[..end])
}

/// Lines starting with '-', '+' or ' ': what changed between two texts, with a little context.
pub fn diff(old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let mut out: Vec<String> = a[head.saturating_sub(3)..head].iter().map(|l| format!(" {l}")).collect();
    out.extend(a[head..a.len() - tail].iter().map(|l| format!("-{l}")));
    out.extend(b[head..b.len() - tail].iter().map(|l| format!("+{l}")));
    out.extend(a[a.len() - tail..].iter().take(3).map(|l| format!(" {l}")));
    clip(&out.join("\n"))
}

fn str_of<'a>(v: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter().find_map(|k| v[*k].as_str().filter(|s| !s.is_empty())).unwrap_or("")
}

/// Text of a tool result: a string, or a list of blocks.
fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(|b| b["text"].as_str().or_else(|| b["content"]["text"].as_str())).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// One of Claude's limits, from its name there ("five_hour", "seven_day_opus") and the share used in %.
fn claude_limit(key: &str, used: f64, resets_at: Value) -> Value {
    let name = (!matches!(key, "five_hour" | "seven_day")).then(|| key.replace('_', " "));
    json!({"minutes": if key.starts_with("five_hour") { 300 } else { 10080 }, "used": used, "resets_at": resets_at, "name": name})
}

fn claude_act(tool: &str) -> &'static str {
    match tool {
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => "edit",
        "Bash" | "PowerShell" => "command",
        "Read" => "read",
        "Grep" | "Glob" | "ToolSearch" => "search",
        "WebFetch" | "WebSearch" => "web",
        "Task" | "Agent" => "agent",
        "TodoWrite" => "todo",
        _ => "other",
    }
}

fn todos(list: &Value, text: &str) -> String {
    let mark = |s: &Value| match s.as_str() {
        Some("completed") => "☑",
        Some("in_progress") => "▸",
        _ => "☐",
    };
    list.as_array().into_iter().flatten().map(|t| format!("{} {}", mark(&t["status"]), t[text].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n")
}

fn claude_tool(name: &str, input: &Value) -> Value {
    let act = claude_act(name);
    let path = str_of(input, &["file_path", "notebook_path"]);
    let mut d = json!({"tool": name, "act": act, "status": "running", "title": str_of(input, &["command", "file_path", "notebook_path", "url", "query", "pattern", "description", "skill", "prompt"])});
    if act == "edit" {
        let text = |k: &str| input[k].as_str().unwrap_or("");
        let body = match name {
            "Write" => diff("", text("content")),
            "NotebookEdit" => diff("", text("new_source")),
            "MultiEdit" => input["edits"].as_array().into_iter().flatten().map(|e| diff(e["old_string"].as_str().unwrap_or(""), e["new_string"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n"),
            _ => diff(text("old_string"), text("new_string")),
        };
        d["diffs"] = json!([{"path": path, "diff": body}]);
    }
    if act == "todo" {
        d["title"] = json!("");
        d["output"] = json!(todos(&input["todos"], "content"));
    }
    match name {
        "AskUserQuestion" => d["title"] = json!(input["questions"].as_array().into_iter().flatten().filter_map(|q| q["question"].as_str()).collect::<Vec<_>>().join(" ")),
        "ExitPlanMode" => {
            d["act"] = json!("todo"); // the plan stays readable once accepted
            d["output"] = input["plan"].clone();
        }
        _ => {}
    }
    if act == "other" && name != "ExitPlanMode" && d["title"] == "" && input.as_object().is_some_and(|o| !o.is_empty()) {
        d["title"] = json!(input.to_string().chars().take(300).collect::<String>());
    }
    d
}

/// What Claude Code did, from one of its messages: live, or read back from a transcript.
fn claude_result(v: &Value) -> Vec<Out> {
    let results = v["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool_result");
    results
        .map(|b| {
            let mut data = json!({"status": if b["is_error"] == true { "failed" } else { "done" }, "output": clip(&text_of(&b["content"]))});
            let patch = v["tool_use_result"].get("structuredPatch").or_else(|| v["toolUseResult"].get("structuredPatch"));
            let lines: Vec<&str> = patch.and_then(Value::as_array).into_iter().flatten().flat_map(|h| h["lines"].as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
            let path = str_of(v["tool_use_result"].as_object().map_or(&v["toolUseResult"], |_| &v["tool_use_result"]), &["filePath"]);
            if !lines.is_empty() {
                data["diffs"] = json!([{"path": path, "diff": clip(&lines.join("\n"))}]);
            }
            Out::Entry { key: b["tool_use_id"].as_str().unwrap_or("?").into(), kind: "tool", data }
        })
        .collect()
}

fn codex_limits(r: &Value) -> Value {
    let window = |w: &Value| w["usedPercent"].as_f64().map(|used| json!({"minutes": w["windowDurationMins"], "used": used, "resets_at": w["resetsAt"]}));
    json!([&r["primary"], &r["secondary"]].into_iter().filter_map(window).collect::<Vec<_>>())
}

/// `agy usage --json`
pub fn antigravity_limits(v: &Value) -> Value {
    let buckets = v["command"]["data"]["groups"].as_array().into_iter().flatten().flat_map(|g| g["buckets"].as_array().into_iter().flatten());
    json!(buckets
        .filter_map(|b| {
            let left = b["remaining_fraction"].as_f64()?;
            let window = b["window"].as_str().unwrap_or("");
            let minutes = if window.contains("week") { json!(10080) } else if window.contains('5') { json!(300) } else { Value::Null };
            let resets = b["reset_time"].as_str().and_then(parse_rfc3339);
            Some(json!({"minutes": minutes, "used": ((1.0 - left) * 1000.0).round() / 10.0, "resets_at": resets, "name": b["name"].as_str().map(|n| n.trim_end_matches(" Remaining"))}))
        })
        .collect::<Vec<_>>())
}

/// `agy models`: "gemini-helium-high\tGemini Helium (High)", one line per model and effort.
pub fn antigravity_models(text: &str) -> Value {
    let mut out: Vec<Value> = vec![];
    for (id, name) in text.lines().filter_map(|l| l.split_once('\t')) {
        let Some((value, effort)) = id.trim().rsplit_once('-') else { continue };
        let name = name.split(" (").next().unwrap_or(name).trim();
        match out.iter_mut().find(|m| m["value"] == value) {
            Some(m) => m["efforts"].as_array_mut().unwrap().push(json!(effort)),
            None => out.push(json!({"value": value, "name": name, "efforts": [effort]})),
        }
    }
    let order = |e: &Value| ["low", "medium", "high", "xhigh", "max"].iter().position(|x| e == x);
    for m in &mut out {
        m["efforts"].as_array_mut().unwrap().sort_by_key(order);
    }
    json!(out)
}

impl Proto {
    pub fn new(start: Start) -> Self {
        Self {
            start,
            next: 0,
            waiting: HashMap::new(),
            turn: String::new(),
            turns: 0,
            interrupted: false,
            error: None,
            model: String::new(),
            message: String::new(),
            blocks: vec![],
            changes: HashMap::new(),
            part: 0,
            salt: format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)),
        }
    }

    /// Command line, after the program's name.
    pub fn args(&self) -> Vec<String> {
        let s = &self.start;
        let mut a: Vec<String> = match s.agent.as_str() {
            "codex" => return vec!["app-server".into()],
            "antigravity" => return vec!["acp".into()],
            _ => ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--permission-prompt-tool", "stdio"].map(String::from).to_vec(),
        };
        let mut opt = |k: &str, v: &str| a.extend([k.to_string(), v.to_string()]);
        if s.probe {
            // the user's settings hold their default model; no hooks: it would show up as a session
            opt("--setting-sources", "user");
            opt("--settings", r#"{"disableAllHooks":true}"#);
            a.extend(["--strict-mcp-config".into(), "--no-session-persistence".into()]);
            return a;
        }
        // no hooks: the user's own tools would take the assistant for one of their sessions
        opt("--settings", r#"{"disableAllHooks":true}"#);
        opt(if s.resume { "--resume" } else { "--session-id" }, &s.session);
        opt("--permission-mode", match s.access.as_str() { "auto" => "auto", "full" => "bypassPermissions", _ => "manual" });
        opt("--append-system-prompt", &s.system);
        opt("--mcp-config", &json!({"mcpServers": {MCP: {"command": s.mcp.0, "args": s.mcp.1}}}).to_string());
        opt("--allowedTools", &format!("mcp__{MCP}")); // Atlas asks by itself for its own actions
        if !s.model.is_empty() {
            opt("--model", &s.model);
        }
        if !s.effort.is_empty() {
            opt("--effort", &s.effort);
        }
        a
    }

    fn request(&mut self, what: &'static str, method: &str, params: Value) -> Value {
        self.next += 1;
        self.waiting.insert(self.next, what);
        json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params})
    }

    /// First messages to send.
    pub fn hello(&mut self) -> Vec<Value> {
        match self.start.agent.as_str() {
            "codex" => vec![self.request("init", "initialize", json!({"clientInfo": {"name": "atlas", "title": "Atlas", "version": env!("CARGO_PKG_VERSION")}, "capabilities": {"experimentalApi": true}}))],
            "antigravity" => vec![self.request("init", "initialize", json!({"protocolVersion": 1, "clientCapabilities": {}}))],
            _ => vec![json!({"type": "control_request", "request_id": "init", "request": {"subtype": "initialize"}})],
        }
    }

    pub fn prompt(&mut self, text: &str) -> Vec<Value> {
        self.interrupted = false;
        self.error = None;
        self.turns += 1;
        match self.start.agent.as_str() {
            "codex" => {
                let mut p = json!({"threadId": self.start.session, "input": [{"type": "text", "text": text}]});
                if !self.start.effort.is_empty() {
                    p["effort"] = json!(self.start.effort);
                }
                vec![self.request("turn", "turn/start", p)]
            }
            "antigravity" => {
                // no place for instructions in this protocol: they open the conversation
                let text = if self.start.resume || self.turns > 1 { text.to_string() } else { format!("<instructions>{}</instructions>\n\n{text}", self.start.system) };
                vec![self.request("turn", "session/prompt", json!({"sessionId": self.start.session, "prompt": [{"type": "text", "text": text}]}))]
            }
            _ => vec![json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}, "parent_tool_use_id": null})],
        }
    }

    pub fn interrupt(&mut self) -> Vec<Value> {
        self.interrupted = true;
        match self.start.agent.as_str() {
            "codex" => vec![self.request("interrupt", "turn/interrupt", json!({"threadId": self.start.session, "turnId": self.turn}))],
            "antigravity" => vec![json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": self.start.session}})],
            _ => vec![json!({"type": "control_request", "request_id": "interrupt", "request": {"subtype": "interrupt"}})],
        }
    }

    pub fn answer(&mut self, ask: &Ask, a: &Answer) -> Value {
        let id = &ask.raw["id"];
        let labels = |v: &Value| -> Vec<String> {
            match v {
                Value::Array(l) => l.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                v => v.as_str().map(String::from).into_iter().collect(),
            }
        };
        match self.start.agent.as_str() {
            "codex" => {
                let result = match ask.raw["method"].as_str().unwrap_or("") {
                    "item/tool/requestUserInput" => {
                        let by_id: Map<String, Value> = ask.questions.as_array().into_iter().flatten().filter_map(|q| Some((q["id"].as_str()?.to_string(), json!({"answers": labels(a.answers.get(q["question"].as_str()?)?)})))).collect();
                        json!({"answers": by_id})
                    }
                    "mcpServer/elicitation/request" => json!({"action": if a.allow { "accept" } else { "decline" }, "content": if a.allow { json!({}) } else { Value::Null }}),
                    _ => json!({"decision": if a.allow { "accept" } else { "decline" }}),
                };
                json!({"id": id, "result": result})
            }
            "antigravity" => {
                let want = if a.allow { "allow_once" } else { "reject_once" };
                let option = ask.raw["params"]["options"].as_array().into_iter().flatten().find(|o| o["kind"] == want);
                let outcome = option.map_or(json!({"outcome": "cancelled"}), |o| json!({"outcome": "selected", "optionId": o["optionId"]}));
                json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}})
            }
            _ => {
                let mut input = ask.raw["request"]["input"].clone();
                if ask.kind == "question" {
                    input["answers"] = a.answers.iter().map(|(q, v)| (q.clone(), json!(labels(v).join(", ")))).collect::<Map<_, _>>().into();
                }
                let response = if a.allow { json!({"behavior": "allow", "updatedInput": input}) } else { json!({"behavior": "deny", "message": "The user refused. Do not try another way: ask what to do instead."}) };
                json!({"type": "control_response", "response": {"subtype": "success", "request_id": ask.raw["request_id"], "response": response}})
            }
        }
    }

    pub fn read(&mut self, v: &Value) -> Vec<Out> {
        match self.start.agent.as_str() {
            "codex" => self.read_codex(v),
            "antigravity" => self.read_antigravity(v),
            _ => self.read_claude(v),
        }
    }

    fn done(&mut self, error: Option<String>) -> Out {
        // what an interrupted turn reports as an error is what the user asked for
        Out::Done(error.or(self.error.take()).filter(|_| !self.interrupted))
    }

    fn read_claude(&mut self, v: &Value) -> Vec<Out> {
        if v["parent_tool_use_id"].is_string() {
            return vec![]; // inside a subagent
        }
        match v["type"].as_str().unwrap_or("") {
            "control_response" if v["response"]["request_id"] == "init" => {
                let models = v["response"]["response"]["models"].as_array().into_iter().flatten().filter(|m| m["value"] != "default");
                let models: Vec<Value> = models.map(|m| json!({"value": m["value"], "id": m["resolvedModel"], "name": m["displayName"], "efforts": m["supportedEffortLevels"]})).collect();
                let account = &v["response"]["response"]["account"];
                // in a conversation, the agent says so itself
                if self.start.probe && account["tokenSource"] == "none" && account["apiProvider"] == "firstParty" && account["apiKeySource"].as_str().is_none_or(|k| k == "none") {
                    return vec![Out::Models(json!(models)), Out::Done(Some("not_signed_in".into()))];
                }
                let mut out = vec![Out::Models(json!(models)), Out::Ready];
                if self.start.probe {
                    out.push(Out::Write(json!({"type": "control_request", "request_id": "defaults", "request": {"subtype": "get_settings"}})));
                    out.push(Out::Write(json!({"type": "control_request", "request_id": "usage", "request": {"subtype": "get_usage", "skip_behaviors": true}})));
                }
                out
            }
            // an older version answers with an error: no default to show then
            "control_response" if v["response"]["request_id"] == "defaults" => {
                let used = &v["response"]["response"]["applied"];
                vec![Out::Defaults(json!({"model": used["model"], "effort": used["effort"]}))]
            }
            // costs no tokens; null when it cannot tell (older version, API key, service down)
            "control_response" if v["response"]["request_id"] == "usage" => {
                let windows = v["response"]["response"]["rate_limits"].as_object().into_iter().flatten().filter(|(k, _)| k.starts_with("five_hour") || k.starts_with("seven_day"));
                let limits: Vec<Value> = windows
                    .filter_map(|(k, w)| {
                        let resets = w["resets_at"].as_str().and_then(parse_rfc3339);
                        Some(claude_limit(k, w["utilization"].as_f64()?, json!(resets)))
                    })
                    .collect();
                vec![Out::Limits(if limits.is_empty() { Value::Null } else { json!(limits) })]
            }
            "control_request" => {
                let r = &v["request"];
                if r["subtype"] != "can_use_tool" {
                    return vec![Out::Write(json!({"type": "control_response", "response": {"subtype": "error", "request_id": v["request_id"], "error": "not supported by Atlas"}}))];
                }
                let (tool, input) = (r["tool_name"].as_str().unwrap_or("?"), &r["input"]);
                let act = claude_act(tool);
                vec![Out::Ask(Ask {
                    id: v["request_id"].as_str().unwrap_or("").into(),
                    kind: match tool { "AskUserQuestion" => "question", "ExitPlanMode" => "plan", _ => "permission" },
                    act: if matches!(act, "edit" | "command") { act } else { "other" },
                    tool: tool.into(),
                    detail: if tool == "ExitPlanMode" { input["plan"].as_str().unwrap_or("").into() } else { claude_tool(tool, input)["title"].as_str().unwrap_or("").into() },
                    paths: if act == "edit" { vec![str_of(input, &["file_path", "notebook_path"]).into()] } else { vec![] },
                    questions: input["questions"].clone(),
                    raw: v.clone(),
                })]
            }
            "control_cancel_request" => vec![Out::Answered(v["request_id"].as_str().unwrap_or("").into())],
            "stream_event" => {
                let e = &v["event"];
                let index = e["index"].as_u64().unwrap_or(0);
                match e["type"].as_str().unwrap_or("") {
                    "message_start" => {
                        self.message = e["message"]["id"].as_str().unwrap_or("?").into();
                        self.blocks.clear();
                        vec![Out::Busy]
                    }
                    "content_block_start" => {
                        if let Some(kind) = match e["content_block"]["type"].as_str() { Some("text") => Some("text"), Some("thinking") => Some("thinking"), _ => None } {
                            self.blocks.push((index, format!("{}:{index}", self.message), kind, false));
                        }
                        vec![]
                    }
                    "content_block_delta" => {
                        let text = str_of(&e["delta"], &["text", "thinking"]);
                        let block = self.blocks.iter().find(|b| b.0 == index).filter(|_| !text.is_empty());
                        block.map(|b| Out::Delta { key: b.1.clone(), kind: b.2, text: text.into() }).into_iter().collect()
                    }
                    _ => vec![],
                }
            }
            // written by Claude Code itself: an error, which the result repeats
            "assistant" if v["message"]["model"] == "<synthetic>" => vec![],
            "assistant" => {
                let m = &v["message"];
                let mut out = vec![];
                for (i, b) in m["content"].as_array().into_iter().flatten().enumerate() {
                    let kind = match b["type"].as_str() { Some("text") => "text", Some("thinking") => "thinking", Some("tool_use") => "tool", _ => continue };
                    if kind == "tool" {
                        out.push(Out::Entry { key: b["id"].as_str().unwrap_or("?").into(), kind, data: claude_tool(b["name"].as_str().unwrap_or("?"), &b["input"]) });
                        continue;
                    }
                    let same = m["id"] == self.message.as_str();
                    let key = match self.blocks.iter_mut().find(|b| same && b.2 == kind && !b.3) {
                        Some(b) => { b.3 = true; b.1.clone() }
                        None => format!("{}:{i}", v["uuid"].as_str().unwrap_or("?")),
                    };
                    if let Some(text) = b[kind].as_str().filter(|t| !t.trim().is_empty()) {
                        out.push(Out::Entry { key, kind, data: json!({"text": text}) });
                    }
                }
                let n = |k: &str| m["usage"][k].as_i64().unwrap_or(0);
                let used = n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens") + n("output_tokens");
                if used > 0 {
                    self.model = m["model"].as_str().unwrap_or("").into();
                    out.push(Out::Context(used, None));
                }
                out
            }
            "user" => claude_result(v),
            "system" => match v["subtype"].as_str().unwrap_or("") {
                "init" => vec![Out::Session(v["session_id"].as_str().unwrap_or("").into())],
                "compact_boundary" => vec![Out::Entry { key: v["uuid"].as_str().unwrap_or("?").into(), kind: "notice", data: json!({"code": "compacted"}) }],
                "api_retry" => {
                    let text = str_of(v, &["error", "message", "error_message"]).to_string();
                    vec![Out::Entry { key: format!("retry:{}:{}", self.salt, self.turns), kind: "notice", data: json!({"code": "retry", "text": text}) }]
                }
                _ => vec![],
            },
            "rate_limit_event" => {
                let windows = v["rate_limit_info"]["unifiedWindows"].as_object().into_iter().flatten();
                let limits: Vec<Value> = windows
                    .filter_map(|(k, w)| Some(claude_limit(k, (w["utilization"].as_f64()? * 1000.0).round() / 10.0, w["resetsAt"].clone())))
                    .collect();
                if limits.is_empty() { vec![] } else { vec![Out::Limits(json!(limits))] }
            }
            "result" => {
                let mut out = vec![];
                let usage = v["modelUsage"].as_object();
                // the name may carry a suffix such as "[1m]"
                let window = usage.and_then(|m| m.iter().find(|(k, _)| !self.model.is_empty() && k.starts_with(&self.model))).and_then(|(_, u)| u["contextWindow"].as_i64());
                if window.is_some() {
                    out.push(Out::Context(0, window));
                }
                let error = (v["is_error"] == true).then(|| {
                    let list = v["errors"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
                    let text = [str_of(v, &["result"]), &list, str_of(v, &["subtype"])].into_iter().find(|s| !s.is_empty()).unwrap_or("error").to_string();
                    text
                });
                out.push(self.done(error));
                out
            }
            _ => vec![],
        }
    }

    fn codex_item(&mut self, i: &Value) -> Vec<Out> {
        let key = i["id"].as_str().unwrap_or("?").to_string();
        let status = match i["status"].as_str() { Some("inProgress") => "running", Some("failed" | "declined") => "failed", _ => "done" };
        let tool = |tool: &str, act: &str, title: String, more: Value| {
            let mut data = json!({"tool": tool, "act": act, "title": title, "status": status});
            data.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
            vec![Out::Entry { key: key.clone(), kind: "tool", data }]
        };
        match i["type"].as_str().unwrap_or("") {
            "userMessage" | "hookPrompt" => vec![],
            "agentMessage" => match i["text"].as_str().filter(|t| !t.trim().is_empty()) {
                Some(t) => vec![Out::Entry { key, kind: "text", data: json!({"text": t}) }],
                None => vec![],
            },
            "reasoning" => {
                let text = i["summary"].as_array().into_iter().flatten().filter_map(|s| s.as_str().or_else(|| s["text"].as_str())).collect::<Vec<_>>().join("\n\n");
                if text.is_empty() { vec![] } else { vec![Out::Entry { key, kind: "thinking", data: json!({"text": text}) }] }
            }
            "commandExecution" => tool("Shell", "command", codex_command(i), json!({"output": i["aggregatedOutput"].as_str().map(clip), "exit": i["exitCode"]})),
            "fileChange" => {
                self.changes.insert(key.clone(), i["changes"].clone());
                let changes = i["changes"].as_array().into_iter().flatten();
                let diffs: Vec<Value> = changes
                    .map(|c| {
                        let text = c["diff"].as_str().unwrap_or("");
                        let body = match c["kind"]["type"].as_str() { Some("add") => diff("", text), Some("delete") => diff(text, ""), _ => clip(text) };
                        json!({"path": c["path"], "diff": body})
                    })
                    .collect();
                let title = diffs.iter().filter_map(|d| d["path"].as_str()).collect::<Vec<_>>().join(", ");
                tool("Edit", "edit", title, json!({"diffs": diffs}))
            }
            "mcpToolCall" => tool(&format!("{} · {}", i["server"].as_str().unwrap_or("MCP"), i["tool"].as_str().unwrap_or("?")), "other", i["arguments"].to_string().chars().take(300).collect(),
                json!({"output": clip(&[text_of(&i["result"]["content"]), i["error"]["message"].as_str().unwrap_or("").into()].concat())})),
            "webSearch" => tool("Web", "web", i["query"].as_str().unwrap_or("").into(), json!({})),
            "contextCompaction" => vec![Out::Entry { key, kind: "notice", data: json!({"code": "compacted"}) }],
            other => tool(other, "other", str_of(i, &["title", "prompt", "query", "path", "text"]).chars().take(300).collect(), json!({})),
        }
    }

    fn read_codex(&mut self, v: &Value) -> Vec<Out> {
        let (method, p) = (v["method"].as_str().unwrap_or(""), &v["params"]);
        if method.is_empty() {
            let what = v["id"].as_u64().and_then(|id| self.waiting.remove(&id)).unwrap_or("");
            let error = v["error"]["message"].as_str().map(String::from);
            return match (what, error) {
                ("init" | "thread" | "turn", Some(e)) => vec![self.done(Some(e))],
                ("init", None) => {
                    let mut out = vec![json!({"method": "initialized"}), self.request("models", "model/list", json!({})), self.request("limits", "account/rateLimits/read", Value::Null)];
                    if self.start.probe {
                        out.push(self.request("defaults", "config/read", json!({})));
                    } else {
                        let s = self.start.clone();
                        // its sandbox cannot reach Windows: outside of it, each command is approved by the user (ask) or by Codex's reviewer (auto)
                        let (sandbox, policy, reviewer) = match s.access.as_str() {
                            "full" => ("danger-full-access", "never", "user"),
                            "auto" => ("workspace-write", "on-request", "auto_review"),
                            _ => ("danger-full-access", "untrusted", "user"),
                        };
                        let mut q = json!({
                            "cwd": s.cwd, "sandbox": sandbox, "approvalPolicy": policy, "approvalsReviewer": reviewer, "developerInstructions": s.system,
                            // Atlas may wait for the user during a call
                            "config": {format!("mcp_servers.{MCP}"): {"command": s.mcp.0, "args": s.mcp.1, "tool_timeout_sec": 3600, "default_tools_approval_mode": "approve"}},
                        });
                        if !s.model.is_empty() {
                            q["model"] = json!(s.model);
                        }
                        let method = if s.resume { "thread/resume" } else { "thread/start" };
                        if s.resume {
                            q["threadId"] = json!(s.session);
                            q["excludeTurns"] = json!(true);
                        }
                        out.push(self.request("thread", method, q));
                    }
                    out.into_iter().map(Out::Write).collect()
                }
                ("thread", None) => {
                    self.start.session = v["result"]["thread"]["id"].as_str().unwrap_or("").into();
                    vec![Out::Session(self.start.session.clone()), Out::Ready]
                }
                ("turn", None) => {
                    self.turn = v["result"]["turn"]["id"].as_str().unwrap_or("").into();
                    vec![]
                }
                ("models", None) => {
                    let list = v["result"]["data"].as_array().into_iter().flatten().filter(|m| m["hidden"] != true);
                    let efforts = |m: &Value| m["supportedReasoningEfforts"].as_array().into_iter().flatten().map(|e| e["reasoningEffort"].clone()).collect::<Vec<_>>();
                    vec![Out::Models(json!(list.map(|m| json!({"value": m["id"], "name": m["displayName"], "efforts": efforts(m), "default": m["isDefault"], "effort": m["defaultReasoningEffort"]})).collect::<Vec<_>>()))]
                }
                ("defaults", _) => {
                    let c = &v["result"]["config"];
                    vec![Out::Defaults(json!({"model": c["model"], "effort": c["model_reasoning_effort"]}))]
                }
                ("limits", None) => vec![Out::Limits(codex_limits(&v["result"]["rateLimits"]))],
                ("limits", Some(e)) if self.start.probe => vec![Out::Done(Some(e))],
                _ => vec![],
            };
        }
        // Codex may run threads of its own (subagents): only what they ask concerns the user
        let ours = p["threadId"].as_str().is_none_or(|t| t == self.start.session);
        if v.get("id").is_some() {
            return self.codex_request(v);
        }
        if !ours {
            return vec![];
        }
        let delta = |kind| vec![Out::Delta { key: p["itemId"].as_str().unwrap_or("?").into(), kind, text: p["delta"].as_str().unwrap_or("").into() }];
        match method {
            "turn/started" => {
                self.turn = p["turn"]["id"].as_str().unwrap_or("").into();
                vec![Out::Busy]
            }
            "item/started" | "item/completed" => self.codex_item(&p["item"]),
            "item/agentMessage/delta" => delta("text"),
            "item/reasoning/summaryTextDelta" => delta("thinking"),
            "thread/tokenUsage/updated" => vec![Out::Context(p["tokenUsage"]["last"]["totalTokens"].as_i64().unwrap_or(0), p["tokenUsage"]["modelContextWindow"].as_i64())],
            "account/rateLimits/updated" => vec![Out::Limits(codex_limits(&p["rateLimits"]))],
            "serverRequest/resolved" => vec![Out::Answered(p["requestId"].to_string())],
            "error" if p["willRetry"] != true => {
                self.error = p["error"]["message"].as_str().map(String::from);
                vec![]
            }
            "turn/completed" => {
                let error = (p["turn"]["status"] == "failed").then(|| p["turn"]["error"]["message"].as_str().unwrap_or("error").to_string());
                if error.is_none() {
                    self.error = None;
                }
                vec![self.done(error)]
            }
            _ => vec![],
        }
    }

    fn codex_request(&mut self, v: &Value) -> Vec<Out> {
        let p = &v["params"];
        let ask = Ask { id: v["id"].to_string(), kind: "permission", act: "other", raw: v.clone(), questions: Value::Null, ..Default::default() };
        let ask = match v["method"].as_str().unwrap_or("") {
            "item/commandExecution/requestApproval" => Ask { act: "command", tool: "Shell".into(), detail: codex_command(p), ..ask },
            "item/fileChange/requestApproval" => {
                let changes = p["itemId"].as_str().and_then(|i| self.changes.get(i)).cloned().unwrap_or_default();
                let mut paths: Vec<String> = changes.as_array().into_iter().flatten().flat_map(|c| [c["path"].as_str(), c["kind"]["move_path"].as_str()]).flatten().map(String::from).collect();
                paths.extend(p["grantRoot"].as_str().map(String::from));
                Ask { act: "edit", tool: "Edit".into(), detail: paths.join(", "), paths, ..ask }
            }
            "item/tool/requestUserInput" => Ask { kind: "question", questions: p["questions"].clone(), ..ask },
            // approval of an MCP tool; a form to fill in is refused
            "mcpServer/elicitation/request" if p["requestedSchema"]["properties"].as_object().is_none_or(|o| o.is_empty()) => Ask { tool: p["serverName"].as_str().unwrap_or("MCP").into(), detail: p["message"].as_str().unwrap_or("").into(), ..ask },
            "mcpServer/elicitation/request" => return vec![Out::Write(json!({"id": v["id"], "result": {"action": "decline", "content": null}}))],
            _ => return vec![Out::Write(json!({"id": v["id"], "error": {"code": -32601, "message": "not supported by Atlas"}}))],
        };
        vec![Out::Ask(ask)]
    }

    fn read_antigravity(&mut self, v: &Value) -> Vec<Out> {
        let p = &v["params"];
        match v["method"].as_str().unwrap_or("") {
            "" => {
                let what = v["id"].as_u64().and_then(|id| self.waiting.remove(&id)).unwrap_or("");
                let error = v["error"]["message"].as_str().map(|m| [m, str_of(&v["error"]["data"], &["details", "message"])].join(" ").trim().to_string());
                match (what, error) {
                    ("init" | "session" | "turn", Some(e)) => vec![self.done(Some(e))],
                    ("init", None) => {
                        let s = self.start.clone();
                        let servers = if s.probe { json!([]) } else { json!([{"name": MCP, "command": s.mcp.0, "args": s.mcp.1, "env": []}]) };
                        let mut q = json!({"cwd": s.cwd, "mcpServers": servers});
                        if s.resume {
                            q["sessionId"] = json!(s.session);
                        }
                        vec![Out::Write(self.request("session", if s.resume { "session/resume" } else { "session/new" }, q))]
                    }
                    ("session", None) if self.start.probe => {
                        let options = v["result"]["configOptions"].as_array();
                        let current = |id: &str| options.into_iter().flatten().find(|o| o["id"] == id).map(|o| o["currentValue"].clone());
                        vec![Out::Defaults(json!({"model": current("model"), "effort": current("thought_level")}))]
                    }
                    ("session", None) => {
                        if let Some(id) = v["result"]["sessionId"].as_str() {
                            self.start.session = id.into();
                        }
                        let s = self.start.clone();
                        // no "full" there, and "auto" runs in a sandbox that hides Windows: full = the default mode, where Atlas says yes to everything
                        let mode = if s.access == "auto" { "auto" } else { "default" };
                        let mut out = vec![Out::Session(s.session.clone())];
                        for (id, value) in [("model", s.model.as_str()), ("thought_level", &s.effort), ("mode", mode)] {
                            if !value.is_empty() {
                                out.push(Out::Write(self.request(if id == "mode" { "mode" } else { "option" }, "session/set_config_option", json!({"sessionId": s.session, "configId": id, "value": value}))));
                            }
                        }
                        out
                    }
                    // the mode is set last: without it the agent might act more freely than the user chose
                    ("mode", None) => vec![Out::Ready],
                    ("mode", Some(e)) => vec![self.done(Some(e))],
                    ("turn", None) => {
                        let reason = v["result"]["stopReason"].as_str().unwrap_or("");
                        let error = matches!(reason, "refusal" | "max_tokens" | "max_turn_requests").then(|| reason.replace('_', " "));
                        vec![self.done(error)]
                    }
                    _ => vec![],
                }
            }
            "session/request_permission" => {
                let t = &p["toolCall"];
                let data = acp_tool(t);
                let act = match data["act"].as_str() { Some("edit") => "edit", Some("command") => "command", _ => "other" };
                let mut paths: Vec<String> = vec![];
                if act == "edit" {
                    paths.extend(t["locations"].as_array().into_iter().flatten().filter_map(|l| l["path"].as_str()).map(String::from));
                    paths.extend(t["content"].as_array().into_iter().flatten().filter_map(|c| c["path"].as_str()).map(String::from));
                    paths.dedup();
                }
                vec![Out::Ask(Ask { id: v["id"].to_string(), kind: "permission", act, tool: data["tool"].as_str().unwrap_or("?").into(), detail: data["title"].as_str().unwrap_or("").into(), paths, questions: Value::Null, raw: v.clone() })]
            }
            "session/update" => {
                let u = &p["update"];
                if u["sessionUpdate"] == "tool_call" {
                    self.part += 1;
                }
                let delta = |kind| vec![Out::Delta { key: format!("{}:{}:{}:{kind}", self.salt, self.part, u["messageId"].as_str().map_or(self.turns.to_string(), String::from)), kind, text: u["content"]["text"].as_str().unwrap_or("").into() }];
                match u["sessionUpdate"].as_str().unwrap_or("") {
                    "agent_message_chunk" => delta("text"),
                    "agent_thought_chunk" => delta("thinking"),
                    "tool_call" | "tool_call_update" => vec![Out::Entry { key: u["toolCallId"].as_str().unwrap_or("?").into(), kind: "tool", data: acp_tool(u) }],
                    "plan" => vec![Out::Entry { key: format!("plan:{}:{}", self.salt, self.turns), kind: "tool", data: json!({"tool": "Plan", "act": "todo", "title": "", "status": "done", "output": todos(&u["entries"], "content")}) }],
                    "usage_update" => vec![Out::Context(u["used"].as_i64().unwrap_or(0), u["size"].as_i64())],
                    _ => vec![],
                }
            }
            _ if v.get("id").is_some() => vec![Out::Write(json!({"jsonrpc": "2.0", "id": v["id"], "error": {"code": -32601, "message": "not supported by Atlas"}}))],
            _ => vec![],
        }
    }
}

/// The command as the model wrote it, without the shell Codex wraps it in.
fn codex_command(i: &Value) -> String {
    let actions: Vec<&str> = i["commandActions"].as_array().into_iter().flatten().filter_map(|a| a["command"].as_str()).collect();
    let full = i["command"].as_str().unwrap_or("");
    // shorten only when nothing is hidden: the user must see everything that will run
    if let [one] = actions[..] {
        let quote = |c| matches!(c, '\'' | '"');
        if full.split_once(one).is_some_and(|(before, after)| before.trim_end_matches(quote).ends_with("c ") && after.trim_matches(quote).is_empty()) {
            return one.into();
        }
    }
    full.into()
}

/// Only the fields the update carries: the rest is already known.
fn acp_tool(u: &Value) -> Value {
    let mut d = Map::new();
    if let Some(kind) = u["kind"].as_str() {
        let act = match kind { "edit" | "delete" | "move" => "edit", "execute" => "command", "read" => "read", "search" => "search", "fetch" => "web", _ => "other" };
        d.insert("act".into(), json!(act));
        // named like Claude Code does
        let own = (u["name"] == "call_mcp_tool").then(|| Some(format!("mcp__{}__{}", u["rawInput"]["ServerName"].as_str()?, u["rawInput"]["ToolName"].as_str()?))).flatten();
        d.insert("tool".into(), json!(own.as_deref().or(u["name"].as_str()).unwrap_or(kind)));
    }
    let title = str_of(&u["rawInput"], &["CommandLine", "command"]);
    let title = if title.is_empty() { u["title"].as_str().unwrap_or("") } else { title };
    if !title.is_empty() {
        d.insert("title".into(), json!(title));
    }
    if let Some(s) = u["status"].as_str() {
        d.insert("status".into(), json!(match s { "completed" => "done", "failed" => "failed", _ => "running" }));
    }
    let content = u["content"].as_array().into_iter().flatten();
    let diffs: Vec<Value> = content.filter(|c| c["type"] == "diff").map(|c| json!({"path": c["path"], "diff": diff(c["oldText"].as_str().unwrap_or(""), c["newText"].as_str().unwrap_or(""))})).collect();
    if !diffs.is_empty() {
        d.insert("diffs".into(), json!(diffs));
    }
    let output = text_of(&u["content"]);
    if !output.is_empty() {
        d.insert("output".into(), json!(clip(&output)));
    }
    Value::Object(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proto(agent: &str) -> Proto {
        Proto::new(Start { agent: agent.into(), session: "s".into(), cwd: "/p".into(), access: "ask".into(), ..Default::default() })
    }

    /// Entries, deltas and turn ends as short strings.
    fn brief(out: Vec<Out>) -> Vec<String> {
        out.into_iter()
            .map(|o| match o {
                Out::Entry { key, kind, data } => format!("{kind} {key} {}", data["text"].as_str().or(data["status"].as_str()).unwrap_or("")),
                Out::Delta { key, text, .. } => format!("+{key} {text}"),
                Out::Ask(a) => format!("ask {} {} {}", a.kind, a.act, a.detail),
                other => format!("{other:?}"),
            })
            .collect()
    }

    // payloads recorded from Claude Code 2.1.355, Codex 0.166.0 and Antigravity 1.6.2, shortened

    #[test]
    fn follows_a_claude_turn() {
        let mut p = proto("claude");
        assert_eq!(brief(p.read(&json!({"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}}}))), ["Busy"]);
        p.read(&json!({"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"text"}}}));
        assert_eq!(brief(p.read(&json!({"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hi"}}}))), ["+m1:1 Hi"]);
        // the full text replaces the streamed one
        assert_eq!(brief(p.read(&json!({"type":"assistant","uuid":"u","message":{"id":"m1","model":"claude-haiku-5-5","content":[{"type":"text","text":"Hi!"}]}}))), ["text m1:1 Hi!"]);
        assert!(p.read(&json!({"type":"assistant","parent_tool_use_id":"t","message":{"content":[{"type":"text","text":"sub"}]}})).is_empty());
        let limits = p.read(&json!({"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"five_hour":{"utilization":0.08,"resetsAt":5},"seven_day":{"utilization":0.11,"resetsAt":7}}}}));
        let [Out::Limits(l)] = &limits[..] else { panic!() };
        assert_eq!((&l[0]["minutes"], &l[0]["used"], &l[1]["used"]), (&json!(300), &json!(8.0), &json!(11.0)));
        let end = p.read(&json!({"type":"result","subtype":"success","is_error":false,"modelUsage":{"claude-haiku-5-5":{"contextWindow":200000}}}));
        assert!(matches!(end[..], [Out::Done(None)]), "no usage was seen, so no window: {end:?}");
        p.interrupt();
        assert!(matches!(p.read(&json!({"type":"result","subtype":"error_during_execution","is_error":true}))[..], [Out::Done(None)]));
        p.prompt("x");
        assert!(matches!(&p.read(&json!({"type":"result","is_error":true,"result":"Not logged in"}))[..], [Out::Done(Some(e))] if e == "Not logged in"));
    }

    #[test]
    fn sees_a_signed_out_claude() {
        let init = |account: Value| json!({"type":"control_response","response":{"request_id":"init","response":{"models":[],"account":account}}});
        let mut p = Proto::new(Start { agent: "claude".into(), probe: true, ..Default::default() });
        assert!(matches!(&p.read(&init(json!({"tokenSource":"none","apiProvider":"firstParty"})))[..], [Out::Models(_), Out::Done(Some(e))] if e == "not_signed_in"));
        assert!(matches!(p.read(&init(json!({"subscriptionType":"max","apiProvider":"firstParty"})))[..], [Out::Models(_), Out::Ready, Out::Write(_), Out::Write(_)]));
        assert!(p.read(&json!({"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"Not logged in"}]}})).is_empty());
    }

    #[test]
    fn reads_the_usage_of_claude() {
        let mut p = Proto::new(Start { agent: "claude".into(), probe: true, ..Default::default() });
        let mut read = |r: Value| match p.read(&json!({"type":"control_response","response":{"request_id":"usage","response":r}})).pop() { Some(Out::Limits(l)) => l, o => panic!("{o:?}") };
        let l = read(json!({"rate_limits":{"five_hour":{"utilization":60,"resets_at":"2026-12-22T18:50:00+00:00"},"seven_day":{"utilization":20,"resets_at":null},"seven_day_opus":null,"extra_usage":{"utilization":3}}}));
        assert_eq!(l, json!([{"minutes":300,"used":60.0,"resets_at":1797965400,"name":null},{"minutes":10080,"used":20.0,"resets_at":null,"name":null}]));
        assert!(read(json!({"rate_limits_available":false,"rate_limits":null})).is_null());
        assert!(read(Value::Null).is_null(), "older version: an error");
    }

    #[test]
    fn reads_the_defaults_of_each_agent() {
        let probe = |agent: &str| Proto::new(Start { agent: agent.into(), probe: true, ..Default::default() });
        let defaults = |out: Vec<Out>| match &out[..] { [Out::Defaults(d)] => (d["model"].clone(), d["effort"].clone()), o => panic!("{o:?}") };
        let mut p = probe("claude");
        assert_eq!(defaults(p.read(&json!({"type":"control_response","response":{"request_id":"defaults","response":{"applied":{"model":"claude-opus-5-6","effort":"medium"}}}}))), (json!("claude-opus-5-6"), json!("medium")));
        assert_eq!(defaults(p.read(&json!({"type":"control_response","response":{"request_id":"defaults","subtype":"error","error":"unknown"}}))), (Value::Null, Value::Null));
        let mut p = probe("codex");
        p.hello();
        let id = p.read(&json!({"id":1,"result":{}})).into_iter().find_map(|o| match o { Out::Write(w) if w["method"] == "config/read" => Some(w["id"].clone()), _ => None }).unwrap();
        assert_eq!(defaults(p.read(&json!({"id":id,"result":{"config":{"model":"gpt-6-luna","model_reasoning_effort":"low"}}}))), (json!("gpt-6-luna"), json!("low")));
        let mut p = probe("antigravity");
        p.hello();
        p.read(&json!({"id":1,"result":{}}));
        assert_eq!(defaults(p.read(&json!({"id":2,"result":{"sessionId":"s","configOptions":[{"id":"model","currentValue":"gemini-helium"},{"id":"thought_level","currentValue":"high"}]}}))), (json!("gemini-helium"), json!("high")));
    }

    #[test]
    fn answers_claude() {
        let mut p = proto("claude");
        let ask = |p: &mut Proto, v: Value| match p.read(&v).pop() { Some(Out::Ask(a)) => a, o => panic!("{o:?}") };
        let a = ask(&mut p, json!({"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"/p/a","content":"hi\n"}}}));
        assert_eq!((a.act, &a.paths[..]), ("edit", &["/p/a".to_string()][..]));
        let r = p.answer(&a, &Answer { allow: true, ..Default::default() });
        assert_eq!(r["response"]["response"], json!({"behavior":"allow","updatedInput":{"file_path":"/p/a","content":"hi\n"}}));
        assert_eq!(p.answer(&a, &Answer::default())["response"]["response"]["behavior"], "deny");
        let q = ask(&mut p, json!({"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"Color?"}]}}}));
        let answers = json!({"Color?": ["Red", "Blue"]}).as_object().unwrap().clone();
        assert_eq!(p.answer(&q, &Answer { allow: true, answers, ..Default::default() })["response"]["response"]["updatedInput"]["answers"], json!({"Color?": "Red, Blue"}));
    }

    #[test]
    fn follows_a_codex_turn() {
        let mut p = proto("codex");
        p.hello();
        let out = p.read(&json!({"id":1,"result":{}}));
        assert_eq!(out.len(), 4, "initialized, models, limits, thread");
        assert!(matches!(&p.read(&json!({"id":4,"result":{"thread":{"id":"th"}}}))[..], [Out::Session(s), Out::Ready] if s == "th"));
        assert!(p.read(&json!({"method":"item/completed","params":{"threadId":"other","item":{"type":"agentMessage","id":"x","text":"sub"}}})).is_empty());
        p.read(&json!({"method":"item/started","params":{"threadId":"th","item":{"type":"fileChange","id":"f","changes":[{"path":"/p/a","kind":{"type":"add"},"diff":"hi\n"}],"status":"inProgress"}}}));
        let out = p.read(&json!({"method":"item/fileChange/requestApproval","id":0,"params":{"threadId":"th","itemId":"f"}}));
        let [Out::Ask(a)] = &out[..] else { panic!() };
        assert_eq!((a.act, &a.paths[..]), ("edit", &["/p/a".to_string()][..]));
        assert_eq!(p.answer(a, &Answer::default()), json!({"id":0,"result":{"decision":"decline"}}));
        let cmd = |full: &str, parts: Value| codex_command(&json!({"command": full, "commandActions": parts}));
        assert_eq!(cmd("/usr/bin/zsh -lc 'touch b'", json!([{"command":"touch b"}])), "touch b");
        assert_eq!(cmd("zsh -lc 'cat a && rm b'", json!([{"command":"cat a"},{"command":"rm b"}])), "zsh -lc 'cat a && rm b'");
        assert_eq!(cmd("zsh -lc 'cat a > b'", json!([{"command":"cat a"}])), "zsh -lc 'cat a > b'");
        let out = p.read(&json!({"method":"item/tool/requestUserInput","id":7,"params":{"threadId":"th","questions":[{"id":"q1","header":"H","question":"Color?","options":[{"label":"Red","description":""}]}]}}));
        let [Out::Ask(q)] = &out[..] else { panic!() };
        let answers = json!({"Color?": ["Red"]}).as_object().unwrap().clone();
        assert_eq!((q.kind, p.answer(q, &Answer { allow: true, answers, ..Default::default() })), ("question", json!({"id":7,"result":{"answers":{"q1":{"answers":["Red"]}}}})));
        assert!(matches!(&p.read(&json!({"method":"turn/completed","params":{"threadId":"th","turn":{"status":"failed","error":{"message":"limit"}}}}))[..], [Out::Done(Some(e))] if e == "limit"));
    }

    #[test]
    fn follows_an_antigravity_turn() {
        let mut p = proto("antigravity");
        p.hello();
        p.read(&json!({"id":1,"result":{}}));
        let out = p.read(&json!({"id":2,"result":{"sessionId":"c3"}}));
        assert!(matches!(&out[..], [Out::Session(s), Out::Write(w)] if s == "c3" && w["params"]["value"] == "default"));
        assert!(matches!(p.read(&json!({"id":3,"result":{}}))[..], [Out::Ready]));
        let call = json!({"toolCallId":"c","name":"run_command","status":"pending","kind":"execute","title":"touch b","rawInput":{"CommandLine":"touch b.txt"}});
        let out = p.read(&json!({"method":"session/request_permission","id":"1","params":{"toolCall":call,"options":[{"optionId":"allow","kind":"allow_once"},{"optionId":"deny","kind":"reject_once"}]}}));
        let [Out::Ask(a)] = &out[..] else { panic!() };
        assert_eq!((a.act, a.detail.as_str()), ("command", "touch b.txt"));
        assert_eq!(p.answer(a, &Answer::default())["result"]["outcome"]["optionId"], "deny");
        assert_eq!(p.answer(a, &Answer { allow: true, ..Default::default() })["id"], "1");
        let call = json!({"name":"call_mcp_tool","kind":"execute","title":"MCP Tool overview","rawInput":{"Arguments":{},"ServerName":"atlas","ToolName":"overview"}});
        assert_eq!(acp_tool(&call)["tool"], "mcp__atlas__overview");
        let models = antigravity_models("Fetching available models...\ngemini-helium-high\tGemini Helium (High)\ngemini-helium-low\tGemini Helium (Low)\n");
        assert_eq!(models, json!([{"value":"gemini-helium","name":"Gemini Helium","efforts":["low","high"]}]));
        let l = antigravity_limits(&json!({"command":{"data":{"groups":[{"buckets":[{"window":"weekly","remaining_fraction":0.9792,"reset_time":"2026-12-29T14:28:38Z","name":"Weekly"}]}]}}}));
        assert_eq!((&l[0]["used"], &l[0]["minutes"]), (&json!(2.1), &json!(10080)));
    }

    #[test]
    fn shows_only_what_changed() {
        assert_eq!(diff("a\nb\nc\nd\ne", "a\nb\nX\nd\ne"), " a\n b\n-c\n+X\n d\n e");
        assert_eq!(diff("", "x"), "+x");
        assert_eq!(diff("a\na", "a"), " a\n-a");
        assert_eq!(diff("same", "same"), " same");
    }

    #[test]
    fn passes_the_access_to_each_agent() {
        let start = |agent: &str, access: &str| Proto::new(Start { agent: agent.into(), access: access.into(), session: "s".into(), mcp: ("/x/devres.exe".into(), vec!["--mcp-stdio".into()]), ..Default::default() });
        for (access, mode) in [("ask", "manual"), ("auto", "auto"), ("full", "bypassPermissions"), ("", "manual")] {
            let a = start("claude", access).args();
            assert_eq!(a[a.iter().position(|x| x == "--permission-mode").unwrap() + 1], mode);
        }
        for (access, want) in [("ask", ("danger-full-access", "untrusted", "user")), ("auto", ("workspace-write", "on-request", "auto_review")), ("full", ("danger-full-access", "never", "user"))] {
            let mut p = start("codex", access);
            p.hello();
            let q = p.read(&json!({"id":1,"result":{}})).into_iter().find_map(|o| match o { Out::Write(w) if w["method"] == "thread/start" => Some(w["params"].clone()), _ => None }).unwrap();
            assert_eq!((q["sandbox"].as_str().unwrap(), q["approvalPolicy"].as_str().unwrap(), q["approvalsReviewer"].as_str().unwrap()), want);
            assert_eq!(q["config"]["mcp_servers.atlas"]["command"], "/x/devres.exe");
        }
        for (access, mode) in [("ask", "default"), ("auto", "auto"), ("full", "default")] {
            let mut p = start("antigravity", access);
            p.hello();
            p.read(&json!({"id":1,"result":{}}));
            let out = p.read(&json!({"id":2,"result":{"sessionId":"c"}}));
            assert!(matches!(out.last(), Some(Out::Write(w)) if w["params"]["value"] == mode));
        }
    }
}
