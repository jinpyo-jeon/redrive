use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

pub struct Remote {
    child: Child,
    requests: Sender<Value>,
    responses: Receiver<Result<Value>>,
    diagnostics: Receiver<String>,
}

impl Remote {
    #[cfg(target_os = "macos")]
    pub fn connect() -> Result<Self> {
        if let Some(host) = option_env!("REDRIVE_SSH_HOST")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Self::spawn(Command::new("/usr/bin/ssh").args([
                "-T",
                "-oBatchMode=yes",
                "-oConnectTimeout=6",
                "--",
                host,
                "exec ~/bin/redrive-worker --stdio",
            ]))
        } else {
            Self::spawn(Command::new(std::env::current_exe()?).arg("--stdio"))
        }
    }

    fn spawn(command: &mut Command) -> Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut stderr = child.stderr.take().unwrap();
        let (errors, diagnostics) = mpsc::channel();
        thread::spawn(move || {
            let mut tail = Vec::new();
            let mut buf = [0; 1024];
            while let Ok(n) = stderr.read(&mut buf) {
                if n == 0 {
                    break;
                }
                tail.extend_from_slice(&buf[..n]);
                tail.drain(..tail.len().saturating_sub(1024));
            }
            let _ = errors.send(String::from_utf8_lossy(&tail).trim().to_owned());
        });
        let (requests, rx) = mpsc::channel::<Value>();
        let (tx, responses) = mpsc::channel();
        // Keep both pipe writes and reads inside the request deadline.
        thread::spawn(move || {
            if let Err(e) = handshake(&mut output) {
                let _ = tx.send(Err(e));
                return;
            }
            for request in rx {
                let result = (|| {
                    writeln!(input, "{request}")?;
                    let mut line = String::new();
                    ensure!(output.read_line(&mut line)? > 0, "The worker disconnected.");
                    let response: Value = serde_json::from_str(&line)?;
                    ensure!(response.is_object(), "Invalid worker response.");
                    Ok(response)
                })();
                if tx.send(result).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            requests,
            responses,
            diagnostics,
        })
    }

    pub fn request(&mut self, request: Value) -> Result<Value> {
        let kind = request["type"].clone();
        let send = kind == "send";
        let timeout = Duration::from_secs(if send { 25 } else { 12 });
        let result = self.exchange(request, timeout);
        match result {
            Ok(mut response) => {
                if kind == "refresh" {
                    response["requestType"] = kind;
                }
                Ok(response)
            }
            Err(e) => {
                let detail = self
                    .diagnostics
                    .recv_timeout(Duration::from_millis(100))
                    .unwrap_or_default();
                let e = if detail.is_empty() {
                    e
                } else {
                    e.context(detail)
                };
                if send {
                    return Err(e.context("Delivery unconfirmed. Check OMP before you retry."));
                }
                Err(e)
            }
        }
    }

    fn exchange(&self, request: Value, timeout: Duration) -> Result<Value> {
        // A failed handshake already has an error waiting on the response channel.
        let _ = self.requests.send(request);
        self.responses
            .recv_timeout(timeout)
            .context("No worker response before the deadline.")?
    }
}

fn handshake(output: &mut impl BufRead) -> Result<()> {
    let mut startup = output.take(8192);
    let mut line = Vec::new();
    for _ in 0..64 {
        line.clear();
        if startup.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if line == b"REDRIVE/1\n" {
            return Ok(());
        }
    }
    anyhow::bail!("No Redrive handshake. Check the worker version and SSH startup output.")
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shell(script: &str) -> Remote {
        Remote::spawn(Command::new("sh").args(["-c", script])).unwrap()
    }

    #[test]
    fn skips_banners_and_rejects_non_object_replies() {
        let mut remote =
            shell("echo Welcome; echo null; echo REDRIVE/1; read a; echo '{}'; read b; echo null");
        assert_eq!(
            remote.request(json!({"type":"refresh"})).unwrap()["requestType"],
            "refresh"
        );
        assert!(
            remote
                .request(json!({"type":"send"}))
                .unwrap_err()
                .to_string()
                .contains("unconfirmed")
        );
    }

    #[test]
    fn reports_startup_failure_and_bounds_stalled_reads() {
        let mut failed = shell("echo 'Permission denied' >&2; exit 1");
        assert!(
            failed
                .request(json!({}))
                .unwrap_err()
                .to_string()
                .contains("Permission denied")
        );
        let hung = shell("echo REDRIVE/1; read a; read b");
        assert!(
            hung.exchange(json!({}), Duration::from_millis(100))
                .unwrap_err()
                .to_string()
                .contains("deadline")
        );
    }
}
