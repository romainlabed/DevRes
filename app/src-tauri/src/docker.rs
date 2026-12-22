//! Docker Engine API over the Docker Desktop named pipe, or over a distro's
//! /var/run/docker.sock through the agent (native dockerd in WSL).

use crate::agent::Pool;
use serde::Serialize;
use serde_json::{json, Value};
use std::io::{Read, Write};

const PIPES: &[&str] = &["\\\\.\\pipe\\dockerDesktopLinuxEngine", "\\\\.\\pipe\\docker_engine"];

#[derive(Clone, Serialize, PartialEq)]
#[serde(tag = "type", content = "at")]
pub enum Transport {
    Pipe(String),
    Agent(String),
}

#[derive(Clone, Serialize)]
pub struct Engine {
    pub id: String,
    pub label: String,
    pub transport: Transport,
}

fn http(t: &Transport, pool: &Pool, method: &str, path: &str) -> Result<(u16, String), String> {
    match t {
        Transport::Pipe(p) => {
            let mut f = std::fs::OpenOptions::new().read(true).write(true).open(p).map_err(|e| e.to_string())?;
            write!(f, "{method} {path} HTTP/1.0\r\nHost: docker\r\nContent-Length: 0\r\n\r\n").map_err(|e| e.to_string())?;
            let mut buf = Vec::new();
            // the engine closes the pipe after an HTTP/1.0 response; a broken pipe after data is fine
            let _ = f.read_to_end(&mut buf);
            let text = String::from_utf8_lossy(&buf).to_string();
            let (head, body) = text.split_once("\r\n\r\n").ok_or("bad http response")?;
            let status = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
            Ok((status, body.to_string()))
        }
        Transport::Agent(d) => {
            let v = pool.call(d, json!({ "cmd": "docker", "method": method, "path": path }))?;
            Ok((v["status"].as_u64().unwrap_or(0) as u16, v["body"].as_str().unwrap_or("").to_string()))
        }
    }
}

pub fn get(t: &Transport, pool: &Pool, path: &str) -> Result<Value, String> {
    let (st, body) = http(t, pool, "GET", path)?;
    if st >= 400 {
        return Err(format!("docker {st}: {body}"));
    }
    serde_json::from_str(&body).map_err(|e| e.to_string())
}

pub fn send(t: &Transport, pool: &Pool, method: &str, path: &str) -> Result<String, String> {
    let (st, body) = http(t, pool, method, path)?;
    if st >= 400 { Err(format!("docker {st}: {body}")) } else { Ok(body) }
}

/// Finds reachable engines, de-duplicated by engine ID (a distro socket may proxy Docker Desktop).
pub fn detect(pool: &Pool, sock_distros: &[String]) -> Vec<Engine> {
    let mut v: Vec<Engine> = Vec::new();
    let candidates = PIPES
        .iter()
        .map(|p| (Transport::Pipe(p.to_string()), "Docker Desktop".to_string()))
        .chain(sock_distros.iter().map(|d| (Transport::Agent(d.clone()), format!("dockerd ({d})"))));
    for (t, label) in candidates {
        if let Ok(info) = get(&t, pool, "/info") {
            let id = info["ID"].as_str().unwrap_or_default().to_string();
            if !v.iter().any(|e| e.id == id) {
                v.push(Engine { id, label, transport: t });
            }
        }
    }
    v
}

#[derive(Serialize, Clone)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub project: Option<String>,
    pub created: i64,
    pub mem: u64,
    pub anon: u64,
    pub file: u64,
    pub cpu_ns: u64,
    /// % of the PC, filled by the collector from two reads
    pub cpu_pct: Option<f64>,
}

pub fn containers(t: &Transport, pool: &Pool) -> Result<Vec<Container>, String> {
    let list = get(t, pool, "/containers/json?all=1")?;
    let mut out: Vec<Container> = list
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|c| Container {
            id: c["Id"].as_str().unwrap_or_default().to_string(),
            name: c["Names"][0].as_str().unwrap_or_default().trim_start_matches('/').to_string(),
            image: c["Image"].as_str().unwrap_or_default().to_string(),
            state: c["State"].as_str().unwrap_or_default().to_string(),
            status: c["Status"].as_str().unwrap_or_default().to_string(),
            project: c["Labels"]["com.docker.compose.project"].as_str().map(String::from),
            created: c["Created"].as_i64().unwrap_or(0),
            mem: 0,
            anon: 0,
            file: 0,
            cpu_ns: 0,
            cpu_pct: None,
        })
        .collect();
    // one-shot stats, in parallel (each call takes ~100 ms)
    std::thread::scope(|s| {
        for c in out.iter_mut().filter(|c| c.state == "running") {
            s.spawn(move || {
                if let Ok(st) = get(t, pool, &format!("/containers/{}/stats?stream=false&one-shot=true", c.id)) {
                    let m = &st["memory_stats"];
                    c.mem = m["usage"].as_u64().unwrap_or(0);
                    c.anon = m["stats"]["anon"].as_u64().unwrap_or(0);
                    // cgroup v2: file = page cache, counted in usage but reclaimable
                    c.file = m["stats"]["file"].as_u64().or(m["stats"]["inactive_file"].as_u64()).unwrap_or(0);
                    c.cpu_ns = st["cpu_stats"]["cpu_usage"]["total_usage"].as_u64().unwrap_or(0);
                }
            });
        }
    });
    Ok(out)
}

/// `docker system df -v` equivalent, summarized for the UI.
pub fn disk_usage(t: &Transport, pool: &Pool) -> Result<Value, String> {
    let df = get(t, pool, "/system/df")?;
    let arr = |k: &str| df[k].as_array().cloned().unwrap_or_default();
    let images: Vec<Value> = arr("Images")
        .iter()
        .map(|i| json!({
            "id": i["Id"], "tags": i["RepoTags"], "size": i["Size"], "shared": i["SharedSize"],
            "containers": i["Containers"], "created": i["Created"],
        }))
        .collect();
    let volumes: Vec<Value> = arr("Volumes")
        .iter()
        .map(|v| json!({
            "name": v["Name"], "size": v["UsageData"]["Size"], "refs": v["UsageData"]["RefCount"],
            "created": v["CreatedAt"], "project": v["Labels"]["com.docker.compose.project"],
        }))
        .collect();
    let build: Vec<Value> = arr("BuildCache")
        .iter()
        .map(|b| json!({ "id": b["ID"], "size": b["Size"], "in_use": b["InUse"], "shared": b["Shared"], "last_used": b["LastUsedAt"], "type": b["Type"] }))
        .collect();
    let containers: Vec<Value> = arr("Containers").iter().map(|c| json!({ "id": c["Id"], "size_rw": c["SizeRw"] })).collect();
    Ok(json!({
        "layers_size": df["LayersSize"], "images": images, "volumes": volumes,
        "build_cache": build, "containers": containers,
    }))
}

pub fn finished_at(t: &Transport, pool: &Pool, id: &str) -> Option<String> {
    get(t, pool, &format!("/containers/{id}/json")).ok()?["State"]["FinishedAt"].as_str().map(String::from)
}

fn safe_id(id: &str) -> Result<(), String> {
    if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || ":._-/@".contains(c)) && !id.contains("..") {
        Ok(())
    } else {
        Err("invalid id".into())
    }
}

/// kind: container|image|volume|build_cache|project ; op: start|stop|pause|unpause|remove|prune
pub fn action(t: &Transport, pool: &Pool, kind: &str, id: &str, op: &str) -> Result<String, String> {
    if kind != "build_cache" {
        safe_id(id)?;
    }
    let enc = id.replace('/', "%2F").replace(':', "%3A").replace('@', "%40");
    match (kind, op) {
        ("container", "start" | "stop" | "restart" | "pause" | "unpause") => send(t, pool, "POST", &format!("/containers/{id}/{op}")),
        ("container", "remove") => send(t, pool, "DELETE", &format!("/containers/{id}")),
        ("image", "remove") => send(t, pool, "DELETE", &format!("/images/{enc}")),
        ("volume", "remove") => send(t, pool, "DELETE", &format!("/volumes/{enc}")),
        ("build_cache", "prune") => send(t, pool, "POST", "/build/prune"),
        ("project", "stop" | "start") => {
            let filter = format!("{{\"label\":[\"com.docker.compose.project={id}\"]}}");
            let list = get(t, pool, &format!("/containers/json?all=1&filters={}", urlencode(&filter)))?;
            for c in list.as_array().cloned().unwrap_or_default() {
                let cid = c["Id"].as_str().unwrap_or_default();
                send(t, pool, "POST", &format!("/containers/{cid}/{op}"))?;
            }
            Ok(String::new())
        }
        _ => Err(format!("unsupported docker action {kind}/{op}")),
    }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}
