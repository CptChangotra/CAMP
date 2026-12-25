//! JSON-RPC over a child's stdin and stdout, as Codex and Copilot speak it.

use crate::process::{self, Reaper};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{ChildStdout, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    /// One message per line.
    Lines,
    /// `Content-Length` headers, as in the Language Server Protocol.
    Headers,
}

pub struct Client {
    child: Reaper,
    messages: Receiver<Value>,
    framing: Framing,
    next_id: u64,
}

impl Client {
    /// Identifies itself as CAMP, never as one of the vendor's own programs.
    pub fn codex(program: &PathBuf) -> Result<Self> {
        let mut client = Self::start(program, &["app-server"], Framing::Lines)?;
        client.request(
            "initialize",
            json!({"clientInfo": {"name": "camp", "title": "CAMP", "version": env!("CARGO_PKG_VERSION")}}),
        )?;
        client.send(&json!({"method": "initialized", "params": {}}))?;
        Ok(client)
    }

    pub fn copilot(program: &PathBuf) -> Result<Self> {
        let args = ["--server", "--stdio", "--no-auto-update"];
        let mut client = Self::start(program, &args, Framing::Headers)?;
        client.request(
            "connect",
            json!({"clientInfo": {"extensionName": "camp", "extensionVersion": env!("CARGO_PKG_VERSION")}}),
        )?;
        Ok(client)
    }

    fn start(program: &PathBuf, args: &[&str], framing: Framing) -> Result<Self> {
        let mut child = Reaper(
            process::command(program)
                .args(args)
                .current_dir(std::env::temp_dir())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .with_context(|| format!("starting {}", program.display()))?,
        );
        let stdout = child.0.stdout.take().context("no stdout")?;
        let (tx, messages) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut stdout = BufReader::new(stdout);
            while let Some(message) = read_message(&mut stdout, framing) {
                if tx.send(message).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            messages,
            framing,
            next_id: 0,
        })
    }

    fn send(&mut self, message: &Value) -> Result<()> {
        let stdin = self.child.0.stdin.as_mut().context("no stdin")?;
        let body = message.to_string();
        match self.framing {
            Framing::Lines => writeln!(stdin, "{body}")?,
            Framing::Headers => write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len())?,
        }
        Ok(stdin.flush()?)
    }

    pub fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "method": method, "id": id, "params": params}))?;
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let mut message = self
                .messages
                .recv_timeout(left)
                .map_err(|_| anyhow!("no answer to {method}"))?;
            if message["id"].as_u64() != Some(id) || message.get("method").is_some() {
                continue;
            }
            if let Some(error) = message.get("error") {
                bail!("{}", error["message"].as_str().unwrap_or("request refused"));
            }
            return Ok(message["result"].take());
        }
    }
}

impl Drop for Client {
    /// Closing stdin asks the server to leave; the reaper insists.
    fn drop(&mut self) {
        drop(self.child.0.stdin.take());
        for _ in 0..20 {
            if !matches!(self.child.0.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

fn read_message(from: &mut BufReader<ChildStdout>, framing: Framing) -> Option<Value> {
    const MAX_BYTES: usize = 32 * 1024 * 1024;
    loop {
        let mut line = String::new();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if framing == Framing::Lines {
            // Anything that is not a message is chatter.
            if let Ok(message) = serde_json::from_str(&line) {
                return Some(message);
            }
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if !name.eq_ignore_ascii_case("content-length") {
            continue;
        }
        let length: usize = value.trim().parse().ok().filter(|n| *n <= MAX_BYTES)?;
        while !line.trim().is_empty() {
            line.clear();
            if from.read_line(&mut line).ok()? == 0 {
                return None;
            }
        }
        let mut body = vec![0; length];
        from.read_exact(&mut body).ok()?;
        return serde_json::from_slice(&body).ok();
    }
}
