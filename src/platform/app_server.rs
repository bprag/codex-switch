//! One bounded, independent stdio connection. Never expose raw replies or
//! diagnostics from the CLI outside the request handlers.
#[cfg(all(test, target_os = "macos"))]
use crate::platform::codex_command;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Stdio},
    thread,
    time::{Duration, Instant},
};
use switch_core::{Fault, Result};

pub(crate) enum Scope<'a> {
    /// Account and usage probes use this login. All SQLite/logs are temporary.
    Login(&'a Path),
    /// The isolated probe uses a disposable home and ephemeral credentials.
    #[cfg(all(test, target_os = "macos"))]
    Isolated(&'a Path),
}

// std::process::Child does not reap on drop. Own it before extracting
// pipes or starting a reader, since either setup step can fail.
struct ProbeChild(Child);

impl Drop for ProbeChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            crate::perf::current().mark("cli.kill");
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(crate) struct Server {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    line: Vec<u8>,
    id: u32,
}

impl Server {
    fn send(&mut self, message: &Value) -> Result<()> {
        // Serialize one complete line before touching the pipe. The reply
        // reuses this allocation and remains subject to the 1 MiB limit.
        self.line.clear();
        serde_json::to_writer(&mut self.line, message).map_err(|_| Fault::Probe)?;
        self.line.push(b'\n');
        self.input.write_all(&self.line).map_err(|_| Fault::Probe)
    }

    fn initialize(&mut self) -> Result<()> {
        self.call(
            "initialize",
            json!({"clientInfo":{"name":"codex_switch_probe","version":env!("CARGO_PKG_VERSION")},
                   "capabilities":{"experimentalApi":true,"explicitGatewayOauth":true}}),
        )?;
        self.send(&json!({"method":"initialized","params":{}}))
    }

    pub(crate) fn login(&mut self) -> Result<(Value, Value)> {
        let account = self.call("account/read", json!({"refreshToken":false}))?;
        let sessions = self.call(
            "accountSession/list",
            json!({"refreshWorkspaceMetadata":false}),
        )?;
        Ok((account, sessions))
    }

    pub(crate) fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.request(method, params)?.map_err(|_| Fault::Probe)
    }

    // Keep only the numeric error code when a probe expects a documented
    // refusal. A failed RPC can never be mistaken for an empty page.
    pub(crate) fn request(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<std::result::Result<Value, i64>> {
        let _rpc = crate::perf::span(match method {
            "initialize" => "ipc.initialize",
            "config/read" => "ipc.config_read",
            "account/read" => "ipc.account_read",
            "accountSession/list" => "ipc.session_list",
            _ => "ipc.other",
        });
        self.id += 1;
        self.send(&json!({"id":self.id,"method":method,"params":params}))?;
        loop {
            self.line.clear();
            (&mut self.output)
                .take(1_048_576)
                .read_until(b'\n', &mut self.line)
                .map_err(|_| Fault::Probe)?;
            if self.line.last() != Some(&b'\n') {
                return Err(Fault::Probe);
            }
            let mut reply: Value = serde_json::from_slice(&self.line).map_err(|_| Fault::Probe)?;
            if reply.get("method").is_some() && reply.get("id").is_none() {
                continue;
            }
            if reply["id"] != self.id || reply.get("method").is_some() {
                return Err(Fault::Probe);
            }
            return match (reply.get("result"), reply.get("error")) {
                (Some(_), None) => Ok(Ok(reply["result"].take())),
                (None, Some(e)) => Ok(Err(e["code"].as_i64().ok_or(Fault::Probe)?)),
                _ => Err(Fault::Probe),
            };
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn run<T: Send + 'static>(
    scope: Scope<'_>,
    work: impl FnOnce(&mut Server) -> Result<T> + Send + 'static,
) -> Result<T> {
    run_command(
        scope,
        crate::perf::timed("cli.command", codex_command)?,
        &crossbeam_channel::never(),
        work,
    )
}

pub(super) fn run_command<T: Send + 'static>(
    scope: Scope<'_>,
    mut cmd: std::process::Command,
    cancelled: &crate::profiles::Cancelled,
    work: impl FnOnce(&mut Server) -> Result<T> + Send + 'static,
) -> Result<T> {
    let _span = crate::perf::span("cli.session");
    let temp;
    let root = match scope {
        Scope::Login(home) => {
            cmd.env("CODEX_HOME", home);
            temp = tempfile::tempdir().map_err(|_| Fault::Probe)?;
            temp.path()
        }
        #[cfg(all(test, target_os = "macos"))]
        Scope::Isolated(home) => {
            cmd.env_clear()
                .env("HOME", home)
                .env("PATH", "/usr/bin:/bin")
                .env("CODEX_HOME", home);
            home
        }
    };
    let path = serde_json::to_string(root).map_err(|_| Fault::Probe)?;
    cmd.current_dir(root)
        .env("CODEX_SQLITE_HOME", root)
        .args(["app-server", "--stdio", "--log-dir"])
        .arg(root)
        .arg("-c")
        .arg(format!("sqlite_home={path}"));
    #[cfg(all(test, target_os = "macos"))]
    if matches!(scope, Scope::Isolated(_)) {
        cmd.args(["-c", r#"cli_auth_credentials_store="ephemeral""#]);
    }
    let spawn = crate::perf::span("cli.spawn");
    let mut child = ProbeChild(
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| Fault::Probe)?,
    );
    drop(spawn);
    let mut server = Server {
        input: child.0.stdin.take().ok_or(Fault::Probe)?,
        output: BufReader::new(child.0.stdout.take().ok_or(Fault::Probe)?),
        line: Vec::new(),
        id: 0,
    };
    let (tx, rx) = crossbeam_channel::bounded(1);
    let trace = crate::perf::current();
    let queued = crate::perf::span("wait.reader_queue");
    let reader = thread::Builder::new()
        .spawn(move || {
            drop(queued);
            let _context = trace.enter();
            let _reader = crate::perf::span("cli.reader");
            let result = server.initialize().and_then(|_| work(&mut server));
            drop(server);
            let _ = tx.send(result);
        })
        .map_err(|_| Fault::Probe)?;
    // Only stop the child we created. Bound both unanswered requests and teardown.
    let end = Instant::now() + Duration::from_secs(25);
    let wait = crate::perf::span("wait.cli_reply");
    let result = crossbeam_channel::select_biased! {
        recv(cancelled) -> _ => {
            trace.mark("cli.cancelled");
            Err(Fault::SwitchCancelled)
        },
        recv(rx) -> result => result.unwrap_or_else(|_| {
            trace.mark("cli.disconnected");
            Err(Fault::Probe)
        }),
        default(end.saturating_duration_since(Instant::now())) => {
            trace.mark("cli.timeout");
            Err(Fault::Probe)
        },
    };
    drop(wait);
    let _reap = crate::perf::span("wait.cli_reap");
    // Login probes have already returned their read-only RPCs and closed stdio.
    // Reap this private child before touching the login files. Isolated runs
    // that may be persisting test data retain their longer shutdown window.
    let grace = match scope {
        Scope::Login(_) if matches!(result, Err(Fault::SwitchCancelled)) => Duration::ZERO,
        Scope::Login(_) => Duration::from_millis(200),
        #[cfg(all(test, target_os = "macos"))]
        Scope::Isolated(_) => Duration::from_secs(2),
    };
    let end = end.min(Instant::now() + grace);
    while Instant::now() < end && matches!(child.0.try_wait(), Ok(None)) {
        thread::sleep(Duration::from_millis(5));
    }
    drop(child);
    if reader.is_finished() {
        let _ = reader.join();
    }
    result
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn fixture(script: &str) -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        let mut cmd = crate::platform::command("/bin/sh");
        cmd.args(["-c", script]);
        run_command(
            Scope::Login(dir.path()),
            cmd,
            &crossbeam_channel::never(),
            |_| Ok(()),
        )
    }

    #[test]
    fn cancel_wakes_both_readers_without_waiting_for_deadline() {
        let trace = crate::perf::Trace::start();
        let _context = trace.enter();
        let (guard, cancelled) = crossbeam_channel::bounded(0);
        let (ready, started) = crossbeam_channel::bounded(2);
        thread::scope(|scope| {
            let probes = [0, 1].map(|_| {
                let ready = ready.clone();
                let cancelled = cancelled.clone();
                scope.spawn(move || {
                    let _context = trace.enter();
                    let dir = tempfile::tempdir().unwrap();
                    let mut cmd = crate::platform::command("/bin/sh");
                    cmd.args([
                        "-c",
                        r#"read -r init; echo '{"id":1,"result":{}}'; exec /bin/sleep 60"#,
                    ]);
                    run_command(Scope::Login(dir.path()), cmd, &cancelled, move |server| {
                        ready.send(()).unwrap();
                        server.login().map(drop)
                    })
                })
            });
            for _ in 0..2 {
                started.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            let start = Instant::now();
            trace.mark("ui.cancel");
            drop(guard);
            for probe in probes {
                assert_eq!(probe.join().unwrap(), Err(Fault::SwitchCancelled));
            }
            assert!(start.elapsed() < Duration::from_secs(5));
        });
        trace.mark("switch.done");
    }

    #[test]
    fn unavailable_server_does_not_confirm_a_login() {
        assert_eq!(fixture("exit 1"), Err(Fault::Probe));
    }

    #[test]
    #[ignore = "exercises the real 25 second IPC deadline"]
    fn unresponsive_server_is_reaped() {
        let trace = crate::perf::Trace::start();
        let _context = trace.enter();
        let start = Instant::now();
        assert_eq!(fixture("exec /bin/sleep 60"), Err(Fault::Probe));
        assert!(start.elapsed() >= Duration::from_secs(25));
        assert!(start.elapsed() < Duration::from_secs(35));
        assert_eq!(fixture("exit 1"), Err(Fault::Probe));
        trace.mark("switch.done");
    }
}
