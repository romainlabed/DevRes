//! AI assistant: a tool-use loop over DevRes's read tools that ends with a plan of actions.
//! Providers: Claude (Messages API), OpenAI, Ollama (local). The model never runs an action itself:
//! it proposes offer ids (tools.rs); the panel runs them under the user's autonomy setting.

use crate::collector::State;
use crate::settings::Ai;
use crate::tools;
use serde_json::{json, Value};

const SERVICE: &str = "DevRes"; // Windows credential name: keep it, the saved keys are under it

/// Smallest model that does this job well: reading a JSON snapshot and ranking a few recommendations.
pub fn default_model(provider: &str) -> &'static str {
    match provider {
        "openai" => "gpt-6-luna",
        "ollama" => "qwen3:4b",
        _ => "claude-haiku-5-5",
    }
}

/// Claude models that accept server-side `fallbacks: "default"` (Haiku 5.5 does not: the field would 400).
const CLAUDE_FALLBACK_MODELS: &[&str] = &["claude-fable-5-2", "claude-fable-5-1", "claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5"];

/// Models installed in the local Ollama (GET /api/tags).
pub fn ollama_models(url: &str) -> Result<Vec<String>, String> {
    let v: Value = ureq::get(&format!("{}/api/tags", url.trim_end_matches('/')))
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())?;
    Ok(v["models"].as_array().into_iter().flatten().filter_map(|m| m["name"].as_str().map(String::from)).collect())
}

pub fn set_key(provider: &str, key: &str) -> Result<(), String> {
    let e = keyring::Entry::new(SERVICE, provider).map_err(|e| e.to_string())?;
    if key.is_empty() {
        let _ = e.delete_credential();
        Ok(())
    } else {
        e.set_password(key).map_err(|e| e.to_string())
    }
}

pub fn has_key(provider: &str) -> bool {
    keyring::Entry::new(SERVICE, provider).and_then(|e| e.get_password()).is_ok()
}

pub fn key(provider: &str) -> Result<String, String> {
    keyring::Entry::new(SERVICE, provider).and_then(|e| e.get_password()).map_err(|_| "no API key saved".to_string())
}

const GB: f64 = 1_073_741_824.0;

/// "1.4 GB" / "350 MB" for messages to the model and the MCP client.
pub fn human_bytes(b: u64) -> String {
    if b >= 1 << 30 {
        format!("{:.1} GB", b as f64 / GB)
    } else {
        format!("{} MB", b >> 20)
    }
}
fn gb(v: &Value) -> Value {
    v.as_u64().map(|b| json!((b as f64 / GB * 100.0).round() / 100.0)).unwrap_or(Value::Null)
}

/// What gets sent: aggregated numbers and names. Command lines only in "args" mode, already masked.
pub fn payload(st: &State, cfg: &Ai) -> Value {
    let snap = st.last.read().unwrap().clone();
    let with_args = cfg.masking == "args";
    let w = &snap["windows"]["mem"];
    let vm = &snap["wsl"]["vm"];
    let distros: Vec<Value> = snap["wsl"]["per_distro"].as_array().into_iter().flatten().map(|d| {
        json!({
            "name": d["name"],
            "groups_gb": d["groups"].as_array().into_iter().flatten().take(12).map(|g| {
                let mut o = json!({ "name": g["name"], "processes": g["count"], "rss_gb": gb(&g["rss"]), "cpu_seconds": g["cpu"] });
                if with_args {
                    o["top_commands"] = json!(g["procs"].as_array().into_iter().flatten().take(3).map(|p| p["cmd"].clone()).collect::<Vec<_>>());
                }
                o
            }).collect::<Vec<_>>(),
            "services": d["services"].as_array().into_iter().flatten().take(12).map(|s| json!({ "name": s["name"], "mem_gb": gb(&s["mem"]) })).collect::<Vec<_>>(),
            "disk_used_gb": gb(&d["df"]["used"]),
        })
    }).collect();
    let containers: Vec<Value> = snap["docker"]["engines"].as_array().into_iter().flatten().flat_map(|e| {
        e["containers"].as_array().cloned().unwrap_or_default().into_iter().map(|c| json!({
            "name": c["name"], "image": c["image"], "state": c["state"], "status": c["status"],
            "compose_project": c["project"], "mem_gb": gb(&c["mem"]), "cache_gb": gb(&c["file"]),
        }))
    }).collect();
    let settings = st.settings.read().unwrap().clone();
    let active = crate::profiles::active(st).map(|p| p.id);
    let cpu = &snap["windows"]["cpu"];
    let io = &snap["windows"]["io"];
    let mb = |v: &Value| v.as_f64().map(|b| (b / 1_048_576.0 * 10.0).round() / 10.0);
    let pct = |v: &Value| v.as_f64().map(|p| (p * 10.0).round() / 10.0);
    json!({
        "local_time": crate::history::local(&st.db.lock().unwrap(), crate::history::now()),
        "processor": { "used_pct": pct(&cpu["total"]), "temp_c": cpu["temp"], "threads": cpu["cores"].as_array().map(Vec::len) },
        "graphics_cards": snap["windows"]["gpus"].as_array().into_iter().flatten().map(|g| json!({
            "name": g["name"], "used_pct": pct(&g["util"]), "video_memory_used_gb": gb(&g["used"]), "video_memory_total_gb": gb(&g["total"]), "temp_c": g["temp"],
            "top": g["procs"].as_array().into_iter().flatten().filter(|p| p[1].as_f64().unwrap_or(0.0) >= 1.0).take(5).map(|p| json!([p[0], pct(&p[1])])).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "disk_and_network": { "busiest_disk_pct": pct(&io["busy"]), "read_mb_s": mb(&io["read"]), "write_mb_s": mb(&io["write"]), "download_mb_s": mb(&io["down"]), "upload_mb_s": mb(&io["up"]) },
        "busy_in_background": snap["windows"]["hogs"].as_array().into_iter().flatten().map(|h| json!({ "name": h["name"], "cpu_pct": pct(&h["cpu"]), "minutes": h["secs"].as_i64().map(|s| s / 60) })).collect::<Vec<_>>(),
        "cpu_priorities": { "first": settings.cpu.protect, "slow": settings.cpu.slow, "slowing_now": snap["windows"]["priority"]["slowing"] },
        "profiles": settings.profiles.iter().map(|p| json!({ "id": p.id, "name": p.name, "active": active.as_ref() == Some(&p.id) })).collect::<Vec<_>>(),
        "automatic_tasks": settings.rules.iter().map(|r| json!({ "enabled": r.enabled, "metric": r.metric, "above": r.above, "minutes": r.minutes, "action": r.action })).collect::<Vec<_>>(),
        "windows_ram": { "total_gb": gb(&w["total"]), "used_gb": gb(&w["used"]), "standby_gb": gb(&w["standby"]), "compressed_gb": gb(&w["compressed"]), "vmmem_wsl_gb": gb(&w["vmmem"]) },
        // every app above 100 MB: the model can tell background bloat (updaters, launchers) from what the user works with
        "windows_apps": snap["windows"]["groups"].as_array().into_iter().flatten().filter(|g| g["mem"].as_u64().unwrap_or(0) >= 100 << 20).take(40).map(|g| json!({
            "name": g["name"], "processes": g["count"], "gb": gb(&g["mem"]), "cpu_pct": g["cpu"], "system": crate::winsys::protected_name(g["name"].as_str().unwrap_or("")),
        })).collect::<Vec<_>>(),
        "wsl_vm": { "total_gb": gb(&vm["total"]), "programs_gb": gb(&vm["real"]), "cache_gb": gb(&vm["cache"]), "swap_used_gb": gb(&vm["swap_used"]) },
        "distros": distros,
        "containers": containers,
        "volumes": snap["storage"]["volumes"].as_array().into_iter().flatten().map(|v| json!({ "mount": v["mount"], "total_gb": gb(&v["total"]), "free_gb": gb(&v["free"]) })).collect::<Vec<_>>(),
        "installed_programs": programs_for_ai(st),
        "virtual_disks": snap["storage"]["vhdx"].as_array().into_iter().flatten().map(|v| json!({ "owner": v["owner"], "on_windows_gb": gb(&v["allocated"]), "used_inside_gb": gb(&v["used"]), "sparse": v["sparse"] })).collect::<Vec<_>>(),
    })
}

/// Biggest installed programs with their age and last use, only when the user allowed it (Settings › Programs).
fn programs_for_ai(st: &State) -> Value {
    let s = st.settings.read().unwrap().clone();
    if !s.modules.programs || !s.programs.ai {
        return Value::Null;
    }
    let now = crate::history::now();
    let list = crate::programs::cached(st);
    let mut items: Vec<&Value> = list["items"].as_array().into_iter().flatten().filter(|p| p["hidden"] != true).collect();
    items.sort_by_key(|p| std::cmp::Reverse(p["size"].as_u64().unwrap_or(0)));
    let days = |v: &Value| v.as_i64().map(|t| (now - t) / 86400);
    json!({
        "note": "uninstalling is only possible by the user from the Atlas Programs page; recommend, never plan it",
        "items": items.iter().take(40).map(|p| json!({
            "name": p["name"], "publisher": p["publisher"], "version": p["version"], "size_gb": gb(&p["size"]),
            "installed_days_ago": days(&p["installed"]), "last_used_days_ago": days(&p["last_used"]),
            "shared_runtime": p["runtime"], "risk": p["risk"], "toolchain": p["toolchain"],
        })).collect::<Vec<_>>(),
    })
}

// ---------- conversation ----------

/// Provider-native message history, append-only: thinking blocks go back exactly as received.
#[derive(Default, Clone)]
pub struct Chat {
    provider: String,
    model: String,
    messages: Vec<Value>,
    /// outcome of the last plan, prepended to the next user message
    note: Option<String>,
}

pub fn reset(st: &State) {
    *st.chat.lock().unwrap() = Chat::default();
}

/// Remembers what happened to a plan so the model knows on the next message.
pub fn add_note(st: &State, note: String) {
    let mut c = st.chat.lock().unwrap();
    c.note = Some(match c.note.take() {
        Some(n) => format!("{n}\n{note}"),
        None => note,
    });
}

/// (name, description, JSON schema of the input)
pub fn tool_defs() -> Vec<(&'static str, &'static str, Value)> {
    let empty = json!({ "type": "object", "properties": {}, "additionalProperties": false });
    vec![
        ("overview", "Current state of the PC: processor, temperatures, graphics cards, disk and network activity, RAM (Windows, WSL VM, distros, Docker containers), disks, programs busy in the background, CPU priorities, usage profiles and automatic tasks. Start here.", empty.clone()),
        ("list_cleanups", "Everything Atlas found that can be freed now: WSL cache, idle services and containers, unused Docker images/volumes/build cache, bloated virtual disks, old dev caches. Each item has an id to use in propose_plan.", empty),
        ("list_processes", "Running programs with the RAM, processor and graphics card they use: Windows apps, WSL processes, Docker containers. Each has the ids of what can be done to it, for propose_plan: close it, force it to stop, or change its CPU priority (first, slow, normal) without closing it. System processes are never listed.", json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "sort_by": { "type": "string", "enum": ["ram", "cpu", "gpu"], "description": "default ram; use cpu when the PC is slow or hot, gpu for the graphics card" },
                "min_mb": { "type": "integer", "description": "smallest memory considered, default 150; programs using 1 % of the CPU or graphics card are always listed" }
            }
        })),
        ("history", "What happened earlier, up to 7 days back: average and peak of the processor, RAM and graphics card, when the peak was, and the programs behind it. For questions such as why the PC was slow at 3 pm: work out the minutes from local_time.", json!({
            "type": "object", "additionalProperties": false, "required": ["from_minutes_ago"],
            "properties": {
                "from_minutes_ago": { "type": "integer", "description": "start of the period, at most 10080" },
                "to_minutes_ago": { "type": "integer", "description": "end of the period, default 0 (now)" }
            }
        })),
        ("find_dev_caches", "Rescans package and build caches (node_modules, target/, .venv, npm, cargo, pip, gradle, maven, nuget…) in WSL distros and on Windows, keeping those untouched for at least min_idle_days. Slower: a few seconds to a minute.", json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "min_idle_days": { "type": "integer", "description": "default 30" },
                "distro": { "type": "string", "description": "only this WSL distro (skips Windows caches)" }
            }
        })),
        ("find_duplicates", "Finds identical files in a Windows folder (default: the user's profile; app data, hidden folders and node_modules are skipped). The oldest copy is kept; each item is one extra copy. Slow on big folders.", json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "folder": { "type": "string", "description": "absolute Windows path, default the user profile" },
                "min_mb": { "type": "integer", "description": "smallest file size considered, default 10" }
            }
        })),
        ("propose_profile", "Drafts a usage profile (gaming, work, chill…): what to close, stop or prioritize when the user switches to it. Opens as a draft the user edits and saves; nothing runs. Call list_processes first and use only names of Windows apps that run now. It cannot hold programs to launch or commands: the user adds those.", json!({
            "type": "object", "additionalProperties": false, "required": ["name", "summary"],
            "properties": {
                "name": { "type": "string" },
                "summary": { "type": "string", "description": "one or two sentences: what it frees and what it costs" },
                "quit": { "type": "array", "items": { "type": "string" }, "description": "Windows apps to close gently" },
                "docker": { "type": "string", "enum": ["keep", "stop_idle", "stop", "pause"], "description": "running containers; pause frees CPU, not RAM" },
                "wsl": { "type": "string", "enum": ["keep", "stop_idle", "stop"], "description": "prefer stop_idle: it asks when WSL is in use" },
                "idle_minutes": { "type": "integer", "description": "for stop_idle, default 30" },
                "drop_caches": { "type": "boolean" },
                "protect": { "type": "array", "items": { "type": "string" }, "description": "apps that get the CPU first (a game, a voice call)" },
                "slow": { "type": "array", "items": { "type": "string" }, "description": "apps slowed while the CPU is saturated" }
            }
        })),
        ("propose_switch", "Opens the preview of an existing usage profile (ids in overview), or of leaving the active one. The user checks the steps and starts it; nothing runs before.", json!({
            "type": "object", "additionalProperties": false, "required": ["profile_id"],
            "properties": { "profile_id": { "type": "string", "description": "empty string = leave the active profile" } }
        })),
        ("propose_rule", "Drafts an automatic task that Atlas then runs by itself, without AI: when a value stays above a limit, warn, clear the WSL cache, or suggest a profile. The user saves it or not.", json!({
            "type": "object", "additionalProperties": false, "required": ["metric", "above", "minutes", "action", "summary"],
            "properties": {
                "metric": { "type": "string", "enum": ["ram", "cpu", "wsl_cache"] },
                "above": { "type": "number", "description": "% of the PC for ram and cpu, GB for wsl_cache" },
                "minutes": { "type": "integer", "description": "how long above before it runs, 1 to 240" },
                "action": { "type": "string", "enum": ["notify", "drop_caches", "profile"] },
                "profile_id": { "type": "string", "description": "for the action profile, from overview" },
                "summary": { "type": "string", "description": "one sentence: what it is for" }
            }
        })),
        ("propose_plan", "Shows the user a plan of actions. Only ids returned by list_cleanups, list_processes, find_dev_caches or find_duplicates are accepted. Call it once per answer, at the end.", json!({
            "type": "object", "additionalProperties": false, "required": ["summary", "items"],
            "properties": {
                "summary": { "type": "string", "description": "one or two sentences: what the plan frees and why" },
                "items": { "type": "array", "items": {
                    "type": "object", "additionalProperties": false, "required": ["id", "reason"],
                    "properties": { "id": { "type": "string" }, "reason": { "type": "string", "description": "why this one, in a short sentence" } }
                } }
            }
        })),
    ]
}

fn system_prompt(lang: &str, autonomy: &str) -> String {
    let l = if lang == "en" { "English" } else { "French, always with \"vous\"" };
    let rights = match autonomy {
        "all" => "Every action runs as soon as you propose it, except sensitive ones (data loss, forcing a program to stop, stopping WSL) which wait for the user.",
        "safe" => "Safe actions (caches, unused images, build cache, CPU priorities) run as soon as you propose them; the others wait for the user's approval.",
        _ => "Nothing runs without the user's approval: each action of your plan is a proposal.",
    };
    format!(
        "You are the Atlas assistant, on a Windows developer PC running WSL2 and Docker. You find what wastes RAM, processor and disk, explain \
         why the PC is slow, and propose a plan. Look before you speak: call overview first, then list_cleanups to free RAM or disk, list_processes \
         (sort_by cpu, gpu or ram) when something is slow, hot or short of memory or when the user names a program, history when they ask about an earlier \
         moment, and find_dev_caches or find_duplicates for caches, old projects or duplicate files. \
         Explain what really uses memory (programs vs reclaimable cache); point out Windows apps that look useless in the background \
         (updaters, launchers, tray helpers) and say what stopping each one costs. \
         To relieve the processor, prefer CPU priorities, which close nothing, over closing programs; prefer close over force. \
         msedgewebview2 is the web engine shared by many apps, and by the Atlas window itself: say so, and slow it only as a last resort. \
         When you recommend actions, end with exactly one propose_plan call, best safe gain first, using only ids from the tools; never invent \
         an id, a path or a command. To switch to a profile that exists call propose_switch; to create one (gaming, work…) call propose_profile; a profile replaces the plan, never send both; when the user \
         wants something done automatically or regularly call propose_rule. Never propose deleting a Docker volume or a duplicate without saying what is lost. {rights} \
         Messages starting with [Atlas] report what happened to your last plan. Be brief: short paragraphs, no tables. Write in {l}."
    )
}

/// Runs a tool for the model. Returns the result for the model and, for propose_plan, the plan for the UI.
fn run_tool(st: &State, name: &str, input: &Value) -> (Value, Option<Value>) {
    let r = match name {
        "propose_switch" => {
            let id = input["profile_id"].as_str().unwrap_or("");
            let name = st.settings.read().unwrap().profiles.iter().find(|p| p.id == id).map(|p| p.name.clone());
            if id.is_empty() && crate::profiles::active(st).is_none() {
                Err("no profile is active".to_string())
            } else if !id.is_empty() && name.is_none() {
                Err("unknown profile: see overview".to_string())
            } else {
                return (json!("Preview shown, waiting for the user. Do not call more tools: end with one short sentence."), Some(json!({ "type": "switch", "id": id, "name": name })));
            }
        }
        "propose_rule" => match crate::rules::draft(st, input) {
            Ok(r) => return (json!("Draft shown, waiting for the user. Do not call more tools: end with one short sentence."), Some(json!({ "type": "rule", "summary": input["summary"], "rule": r }))),
            Err(e) => Err(e),
        },
        "propose_profile" => {
            let (p, refused) = crate::profiles::draft(&st.last.read().unwrap(), input);
            let msg = format!("Draft shown, waiting for the user. Names left out (not running, or system): {refused:?}. Do not call more tools: end with one short sentence.");
            return (json!(msg), Some(json!({ "type": "profile", "summary": input["summary"], "profile": p })));
        }
        "propose_plan" => {
            let cfg = st.settings.read().unwrap().ai.clone();
            let mut seen = std::collections::HashSet::new();
            let mut items = Vec::new();
            let mut unknown = 0;
            for it in input["items"].as_array().into_iter().flatten() {
                let id = it["id"].as_str().unwrap_or("");
                if !seen.insert(id.to_string()) {
                    continue;
                }
                match tools::offer(st, id) {
                    Some(mut o) => {
                        o["reason"] = it["reason"].clone();
                        o["confirm"] = json!(tools::needs_confirm(&cfg, &o["action"]));
                        items.push(o);
                    }
                    None => unknown += 1,
                }
            }
            // a small model may garble the call: an empty plan would show nothing to approve
            if items.is_empty() {
                return (json!({ "error": format!("nothing shown: `items` must be a separate array of {{id, reason}} with ids from the tools ({unknown} unknown ids). Call propose_plan again.") }), None);
            }
            let auto = items.iter().filter(|o| o["confirm"] == false).count();
            let plan = json!({ "type": "plan", "summary": input["summary"], "items": items });
            let msg = format!(
                "Plan shown: {} actions ({auto} run now under the user's settings, {} wait for approval); {unknown} unknown ids ignored. \
                 Do not call more tools: end with one short sentence.",
                items.len(),
                items.len() - auto
            );
            return (json!(msg), Some(plan));
        }
        n => tools::read(st, n, input),
    };
    (r.unwrap_or_else(|e| json!({ "error": e })), None)
}

fn result_text(v: &Value) -> String {
    v.as_str().map(String::from).unwrap_or_else(|| v.to_string())
}

const MAX_STEPS: usize = 12;

/// One user message → assistant turn(s) with tool calls → events for the panel:
/// {type: text, text} · {type: tool, name} · {type: plan, summary, items} · {type: profile, summary, profile}
/// · {type: switch, id, name} · {type: rule, summary, rule}.
pub fn chat(st: &State, text: &str) -> Result<Value, String> {
    let s = st.settings.read().unwrap().clone();
    let cfg = &s.ai;
    let model = if cfg.model.is_empty() { default_model(&cfg.provider).to_string() } else { cfg.model.clone() };
    // work on a copy: a failed turn leaves the conversation as it was
    let mut c = st.chat.lock().unwrap().clone();
    if c.provider != cfg.provider || c.model != model {
        c = Chat { provider: cfg.provider.clone(), model: model.clone(), messages: vec![], note: c.note };
    }
    let user = match c.note.take() {
        Some(n) => format!("[Atlas] {n}\n\n{text}"),
        None => text.to_string(),
    };
    let system = system_prompt(&s.language, &cfg.autonomy);
    let defs = tool_defs();
    let mut events = Vec::new();

    match cfg.provider.as_str() {
        "claude" => {
            let k = key("claude")?;
            let tools: Vec<Value> = defs.iter().map(|(n, d, sc)| json!({ "name": n, "description": d, "input_schema": sc })).collect();
            let fallback = CLAUDE_FALLBACK_MODELS.contains(&model.as_str());
            let mut headers = vec![("x-api-key", k.as_str()), ("anthropic-version", "2026-10-21")];
            if fallback {
                headers.push(("anthropic-beta", "server-side-fallback-2026-07-01"));
            }
            c.messages.push(json!({ "role": "user", "content": user }));
            for _ in 0..MAX_STEPS {
                let mut body = json!({
                    "model": model, "max_tokens": 16000,
                    "thinking": { "type": "adaptive" }, "output_config": { "effort": "low" },
                    "system": system, "tools": tools, "messages": c.messages,
                });
                if fallback {
                    body["fallbacks"] = json!("default");
                }
                let v = post("https://api.anthropic.com/v1/messages", &headers, &body)?;
                let u = &v["usage"];
                // shortcut: cache reads/writes are counted as plain input; DevRes sets no cache breakpoint, so they stay ~0
                let input = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"].iter().map(|k| u[*k].as_u64().unwrap_or(0)).sum();
                track(st, "claude", v["model"].as_str().unwrap_or(&model), input, u["output_tokens"].as_u64().unwrap_or(0));
                if v["stop_reason"] == "refusal" {
                    return Err(format!("refusal: {}", v["stop_details"]["explanation"].as_str().unwrap_or("declined")));
                }
                let content = v["content"].clone();
                c.messages.push(json!({ "role": "assistant", "content": content }));
                let mut results = Vec::new();
                for b in content.as_array().into_iter().flatten() {
                    match b["type"].as_str() {
                        Some("text") => events.push(json!({ "type": "text", "text": b["text"] })),
                        Some("tool_use") => {
                            let name = b["name"].as_str().unwrap_or("");
                            events.push(json!({ "type": "tool", "name": name }));
                            let (r, plan) = run_tool(st, name, &b["input"]);
                            events.extend(plan);
                            results.push(json!({ "type": "tool_result", "tool_use_id": b["id"], "content": result_text(&r) }));
                        }
                        _ => {}
                    }
                }
                if v["stop_reason"] != "tool_use" || results.is_empty() {
                    break;
                }
                c.messages.push(json!({ "role": "user", "content": results }));
            }
        }
        "openai" | "ollama" => {
            let openai = cfg.provider == "openai";
            let tools: Vec<Value> = defs.iter().map(|(n, d, sc)| json!({ "type": "function", "function": { "name": n, "description": d, "parameters": sc } })).collect();
            let (url, auth) = if openai {
                ("https://api.openai.com/v1/chat/completions".to_string(), Some(format!("Bearer {}", key("openai")?)))
            } else {
                (format!("{}/api/chat", cfg.ollama_url.trim_end_matches('/')), None)
            };
            c.messages.push(json!({ "role": "user", "content": user }));
            for _ in 0..MAX_STEPS {
                let mut msgs = vec![json!({ "role": "system", "content": system })];
                msgs.extend(c.messages.iter().cloned());
                let mut body = json!({ "model": model, "messages": msgs, "tools": tools });
                if !openai {
                    body["stream"] = json!(false);
                }
                let headers: Vec<(&str, &str)> = auth.as_deref().map(|a| vec![("authorization", a)]).unwrap_or_default();
                let v = post(&url, &headers, &body)?;
                if openai {
                    track(st, "openai", v["model"].as_str().unwrap_or(&model), v["usage"]["prompt_tokens"].as_u64().unwrap_or(0), v["usage"]["completion_tokens"].as_u64().unwrap_or(0));
                } else {
                    track(st, "ollama", &model, v["prompt_eval_count"].as_u64().unwrap_or(0), v["eval_count"].as_u64().unwrap_or(0));
                }
                let msg = if openai { v["choices"][0]["message"].clone() } else { v["message"].clone() };
                if let Some(t) = msg["content"].as_str().filter(|t| !t.trim().is_empty()) {
                    events.push(json!({ "type": "text", "text": t }));
                }
                let calls = msg["tool_calls"].as_array().cloned().unwrap_or_default();
                let mut keep = json!({ "role": "assistant", "content": msg["content"].as_str().unwrap_or("") });
                if !calls.is_empty() {
                    keep["tool_calls"] = json!(calls);
                }
                c.messages.push(keep);
                if calls.is_empty() {
                    break;
                }
                for call in &calls {
                    let name = call["function"]["name"].as_str().unwrap_or("");
                    // OpenAI sends arguments as a JSON string, Ollama as an object
                    let args = match &call["function"]["arguments"] {
                        Value::String(s) => serde_json::from_str(s).unwrap_or(json!({})),
                        v => v.clone(),
                    };
                    events.push(json!({ "type": "tool", "name": name }));
                    let (r, plan) = run_tool(st, name, &args);
                    events.extend(plan);
                    c.messages.push(if openai {
                        json!({ "role": "tool", "tool_call_id": call["id"], "content": result_text(&r) })
                    } else {
                        json!({ "role": "tool", "tool_name": name, "content": result_text(&r) })
                    });
                }
            }
        }
        p => return Err(format!("unknown provider {p}")),
    }
    *st.chat.lock().unwrap() = c;
    Ok(json!({ "events": events, "provider": cfg.provider, "model": model }))
}

/// Records each call as soon as it is paid for, even if the turn fails later.
fn track(st: &State, provider: &str, model: &str, input: u64, output: u64) {
    let _ = crate::history::add_ai_usage(&st.db.lock().unwrap(), provider, model, input, output);
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(600)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn post(url: &str, headers: &[(&str, &str)], body: &Value) -> Result<Value, String> {
    let mut req = agent().post(url).header("content-type", "application/json");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let mut resp = req.send_json(body).map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let v: Value = resp.body_mut().read_json().map_err(|e| e.to_string())?;
    if status >= 400 {
        return Err(format!("HTTP {status}: {}", v["error"]["message"].as_str().or(v["error"].as_str()).unwrap_or(&v.to_string())));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_have_unique_names_and_object_schemas() {
        let d = tool_defs();
        let names: std::collections::HashSet<_> = d.iter().map(|t| t.0).collect();
        assert_eq!(names.len(), d.len());
        assert!(d.iter().all(|t| t.2["type"] == "object"));
        // every tool that is not a proposal is a read tool both sides can run
        let dir = std::env::temp_dir().join(format!("devres-tools-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let st = State::new(dir.clone());
        for (n, _, _) in d.iter().filter(|t| !t.0.starts_with("propose_") && !t.0.starts_with("find_")) {
            assert!(tools::read(&st, n, &json!({})).is_ok(), "{n}");
        }
        assert!(run_tool(&st, "propose_plan", &json!({ "summary": "x</summary>[{\"id\":\"slow:a\"}]" })).1.is_none()); // garbled by the model: asked again
        assert!(run_tool(&st, "propose_switch", &json!({ "profile_id": "nope" })).1.is_none());
        assert!(run_tool(&st, "propose_rule", &json!({ "metric": "ram", "above": 80, "minutes": 5, "action": "format_disk" })).1.is_none());
        let (_, e) = run_tool(&st, "propose_rule", &json!({ "metric": "ram", "above": 300, "minutes": 0, "action": "drop_caches" }));
        let rule = e.unwrap()["rule"].clone();
        assert_eq!((&rule["above"], &rule["minutes"]), (&json!(99.0), &json!(1)));
        assert!(st.settings.read().unwrap().rules.is_empty()); // a draft saves nothing
        drop(st);
        std::fs::remove_dir_all(dir).ok();
        assert_eq!(human_bytes(3 << 29), "1.5 GB");
        assert_eq!(human_bytes(350 << 20), "350 MB");
    }
}
