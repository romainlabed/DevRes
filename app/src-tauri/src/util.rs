use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A command that never flashes a console window.
pub fn cmd(prog: &str) -> Command {
    let mut c = Command::new(prog);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// wsl.exe prints UTF-16LE; other tools print UTF-8.
pub fn decode(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes.len() % 2 == 0 && bytes.iter().skip(1).step_by(2).filter(|b| **b == 0).count() * 2 > bytes.len() / 3 {
        let u: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u).replace('\u{feff}', "")
    } else {
        String::from_utf8_lossy(bytes).to_string()
    }
}

/// Runs a command, returns combined output or an error with it.
pub fn run(prog: &str, args: &[&str]) -> Result<String, String> {
    let o = cmd(prog).args(args).output().map_err(|e| format!("{prog}: {e}"))?;
    let text = decode(&o.stdout) + &decode(&o.stderr);
    if o.status.success() { Ok(text) } else { Err(text.trim().to_string()) }
}

const SECRET_HINTS: &[&str] = &["pass", "pwd", "secret", "token", "key", "auth", "credential"];

/// Hides values that look like secrets in a command line: `--password x`, `PASSWORD=x`, URLs with user:pass@.
pub fn mask_cmd(cmd: &str) -> String {
    let mut out = Vec::new();
    let mut hide_next = false;
    for tok in cmd.split_whitespace() {
        if hide_next {
            out.push("***".to_string());
            hide_next = false;
            continue;
        }
        let lower = tok.to_lowercase();
        let secretish = SECRET_HINTS.iter().any(|h| lower.contains(h));
        if let Some((k, _)) = tok.split_once('=') {
            if secretish {
                out.push(format!("{k}=***"));
                continue;
            }
        }
        if let (Some(at), Some(scheme)) = (tok.find('@'), tok.find("://")) {
            if at > scheme {
                out.push(format!("{}***{}", &tok[..scheme + 3], &tok[at..]));
                continue;
            }
        }
        if secretish && tok.starts_with('-') {
            hide_next = true;
        }
        out.push(tok.to_string());
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn masks_secrets() {
        assert_eq!(mask_cmd("postgres -c PGPASSWORD=hunter2"), "postgres -c PGPASSWORD=***");
        assert_eq!(mask_cmd("app --password hunter2 --port 5"), "app --password *** --port 5");
        assert_eq!(mask_cmd("psql postgres://u:pw@db:5432/x"), "psql postgres://***@db:5432/x");
        assert_eq!(mask_cmd("node server.js"), "node server.js");
    }
    #[test]
    fn decodes_utf16() {
        let s: Vec<u8> = "Ubuntu".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(decode(&s), "Ubuntu");
        assert_eq!(decode(b"plain"), "plain");
    }
}
