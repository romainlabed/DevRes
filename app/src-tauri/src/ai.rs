//! Optional AI analysis. Providers: Claude (Messages API), OpenAI, Ollama (local).
//! The AI only explains and recommends; it never triggers an action.

use crate::collector::State;
use crate::settings::Ai;
use serde_json::{json, Value};

const SERVICE: &str = "DevRes";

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

fn claude_body(model: &str, system: String, user: &str) -> (Value, bool) {
    let mut body = json!({
        "model": model,
        "max_tokens": 16000,
        "thinking": { "type": "adaptive" },
        "output_config": { "effort": "low", "format": { "type": "json_schema", "schema": schema() } },
        "system": system,
        "messages": [{ "role": "user", "content": user }],
    });
    let fallback = CLAUDE_FALLBACK_MODELS.contains(&model);
    if fallback {
        body["fallbacks"] = json!("default");
    }
    (body, fallback)
}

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

fn key(provider: &str) -> Result<String, String> {
    keyring::Entry::new(SERVICE, provider).and_then(|e| e.get_password()).map_err(|_| "no API key saved".to_string())
}

const GB: f64 = 1_073_741_824.0;
fn gb(v: &Value) -> Value {
    v.as_u64().map(|b| json!((b as f64 / GB * 100.0).round() / 100.0)).unwrap_or(Value::Null)
}

/// What gets sent: aggregated numbers and names. Command lines only in "args" mode, already masked.
pub fn payload(st: &State, cfg: &Ai) -> Value {
    let snap = st.last.read().unwrap().clone();
    let cand = crate::candidates::compute(st);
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
    json!({
        "windows_ram": { "total_gb": gb(&w["total"]), "used_gb": gb(&w["used"]), "standby_gb": gb(&w["standby"]), "compressed_gb": gb(&w["compressed"]), "vmmem_wsl_gb": gb(&w["vmmem"]) },
        "windows_top_apps": snap["windows"]["groups"].as_array().into_iter().flatten().take(10).map(|g| json!({ "name": g["name"], "gb": gb(&g["mem"]) })).collect::<Vec<_>>(),
        "wsl_vm": { "total_gb": gb(&vm["total"]), "programs_gb": gb(&vm["real"]), "cache_gb": gb(&vm["cache"]), "swap_used_gb": gb(&vm["swap_used"]) },
        "distros": distros,
        "containers": containers,
        "volumes": snap["storage"]["volumes"].as_array().into_iter().flatten().map(|v| json!({ "mount": v["mount"], "total_gb": gb(&v["total"]), "free_gb": gb(&v["free"]) })).collect::<Vec<_>>(),
        "virtual_disks": snap["storage"]["vhdx"].as_array().into_iter().flatten().map(|v| json!({ "owner": v["owner"], "on_windows_gb": gb(&v["allocated"]), "used_inside_gb": gb(&v["used"]), "sparse": v["sparse"] })).collect::<Vec<_>>(),
        "candidates": cand["items"].as_array().into_iter().flatten().take(30).map(|c| json!({
            "kind": c["kind"], "resource": c["resource"], "name": c["label"], "gain_gb": gb(&c["gain"]),
            "idle_days": c["idle_secs"].as_i64().map(|s| s / 86400),
        })).collect::<Vec<_>>(),
        "observed_days": cand["observed_secs"].as_i64().unwrap_or(0) / 86400,
    })
}

fn schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["summary", "recommendations"],
        "properties": {
            "summary": { "type": "string" },
            "recommendations": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["title", "explanation", "target", "resource", "gain_gb", "risk"],
                    "properties": {
                        "title": { "type": "string" },
                        "explanation": { "type": "string" },
                        "target": { "type": "string" },
                        "resource": { "type": "string", "enum": ["ram", "disk"] },
                        "gain_gb": { "type": "number" },
                        "risk": { "type": "string", "enum": ["low", "medium", "high"] }
                    }
                }
            }
        }
    })
}

fn system_prompt(lang: &str) -> String {
    let l = if lang == "en" { "English" } else { "French" };
    format!(
        "You analyze RAM and disk usage of a Windows developer PC running WSL2 and Docker, from a JSON snapshot. \
         Explain what really uses memory (programs vs reclaimable cache) and what wastes disk, then recommend at most 8 concrete actions, \
         biggest safe gain first. Name the exact target (container, service, image, folder, distro). Say when something looks like a finished \
         one-shot job or a forgotten dev server. Never recommend deleting data volumes without warning about data loss (risk high). \
         Keep each explanation to two sentences. Write in {l}."
    )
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

pub fn analyze(st: &State, cfg: &Ai, lang: &str) -> Result<Value, String> {
    let data = payload(st, cfg);
    let model = if cfg.model.is_empty() { default_model(&cfg.provider).to_string() } else { cfg.model.clone() };
    let user = format!("Snapshot:\n{}", serde_json::to_string_pretty(&data).unwrap());
    let text = match cfg.provider.as_str() {
        "claude" => {
            let k = key("claude")?;
            let (body, fallback) = claude_body(&model, system_prompt(lang), &user);
            let mut headers = vec![("x-api-key", k.as_str()), ("anthropic-version", "2026-10-21")];
            if fallback {
                headers.push(("anthropic-beta", "server-side-fallback-2026-07-01"));
            }
            let v = post("https://api.anthropic.com/v1/messages", &headers, &body)?;
            if v["stop_reason"] == "refusal" {
                return Err(format!("refusal: {}", v["stop_details"]["explanation"].as_str().unwrap_or("declined")));
            }
            v["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<String>()
        }
        "openai" => {
            let k = key("openai")?;
            let body = json!({
                "model": model,
                "messages": [{ "role": "system", "content": system_prompt(lang) }, { "role": "user", "content": user }],
                "response_format": { "type": "json_schema", "json_schema": { "name": "devres_analysis", "strict": true, "schema": schema() } },
            });
            let v = post("https://api.openai.com/v1/chat/completions", &[("authorization", &format!("Bearer {k}"))], &body)?;
            v["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string()
        }
        "ollama" => {
            let body = json!({
                "model": model, "stream": false, "format": schema(),
                "messages": [{ "role": "system", "content": system_prompt(lang) }, { "role": "user", "content": user }],
            });
            let v = post(&format!("{}/api/chat", cfg.ollama_url.trim_end_matches('/')), &[], &body)?;
            v["message"]["content"].as_str().unwrap_or("").to_string()
        }
        p => return Err(format!("unknown provider {p}")),
    };
    let mut out: Value = serde_json::from_str(text.trim()).map_err(|e| format!("bad AI JSON: {e}"))?;
    out["model"] = json!(model);
    out["provider"] = json!(cfg.provider);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallbacks_only_where_supported() {
        let (b, f) = claude_body("claude-haiku-5-5", String::new(), "x");
        assert!(!f && b.get("fallbacks").is_none());
        let (b, f) = claude_body("claude-sonnet-5-5", String::new(), "x");
        assert!(f && b["fallbacks"] == "default");
    }
}
