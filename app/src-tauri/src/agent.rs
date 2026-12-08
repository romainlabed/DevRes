//! Talks to devres-agent inside WSL distros (one long-lived process per running distro).

use crate::util::cmd;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static BIN: &[u8] = include_bytes!(env!("DEVRES_AGENT_BIN"));

fn remote_path() -> String {
    format!("/tmp/.devres-agent-{}-{}", env!("CARGO_PKG_VERSION"), BIN.len())
}

/// Copies the agent binary into the distro unless the same build is already there.
fn deploy(distro: &str) -> Result<(), String> {
    let p = remote_path();
    let script = format!("test -x {p} && exit 0; cat > {p}.tmp && chmod 755 {p}.tmp && mv {p}.tmp {p}");
    let mut child = cmd("wsl.exe")
        .args(["-d", distro, "-u", "root", "--exec", "/bin/sh", "-c", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    // broken pipe is expected when the binary is already deployed
    let _ = child.stdin.take().unwrap().write_all(BIN);
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(format!("deploy to {distro}: {}", String::from_utf8_lossy(&out.stderr))) }
}

pub struct Agent {
    child: Mutex<Child>,
    io: Mutex<(ChildStdin, BufReader<ChildStdout>)>,
    next: AtomicU64,
}

impl Agent {
    pub fn spawn(distro: &str) -> Result<Agent, String> {
        deploy(distro)?;
        let mut child = cmd("wsl.exe")
            .args(["-d", distro, "-u", "root", "--exec", &remote_path()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let io = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        Ok(Agent { child: Mutex::new(child), io: Mutex::new(io), next: AtomicU64::new(1) })
    }

    pub fn call(&self, mut req: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        req["id"] = json!(id);
        let mut io = self.io.lock().unwrap();
        writeln!(io.0, "{req}").and_then(|_| io.0.flush()).map_err(|e| format!("agent write: {e}"))?;
        let mut line = String::new();
        if io.1.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            return Err("agent exited".into());
        }
        let resp: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if resp["ok"].as_bool() == Some(true) {
            Ok(resp["data"].clone())
        } else {
            Err(resp["error"].as_str().unwrap_or("agent error").to_string())
        }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.child.lock().unwrap().kill();
    }
}

/// Short-lived agent for long jobs (disk scans) so they don't block the live snapshot.
pub fn oneshot(distro: &str, req: Value) -> Result<Value, String> {
    Agent::spawn(distro)?.call(req)
}

#[derive(Default)]
pub struct Pool {
    agents: Mutex<HashMap<String, Arc<Agent>>>,
}

impl Pool {
    /// Calls the long-lived agent of a distro; restarts it once if it died.
    pub fn call(&self, distro: &str, req: Value) -> Result<Value, String> {
        for _ in 0..2 {
            let agent = {
                let mut m = self.agents.lock().unwrap();
                match m.get(distro) {
                    Some(a) => a.clone(),
                    None => {
                        let a = Arc::new(Agent::spawn(distro)?);
                        m.insert(distro.to_string(), a.clone());
                        a
                    }
                }
            };
            match agent.call(req.clone()) {
                Ok(v) => return Ok(v),
                Err(e) if e.starts_with("agent") => {
                    self.agents.lock().unwrap().remove(distro);
                }
                Err(e) => return Err(e),
            }
        }
        Err("agent unavailable".into())
    }

    /// Stops every agent (so idle distros can shut down) except those listed.
    pub fn retain(&self, keep: &[String]) {
        self.agents.lock().unwrap().retain(|k, _| keep.contains(k));
    }
}
