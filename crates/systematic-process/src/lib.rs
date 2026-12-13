// Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
//! Systematic process manager.
//!
//! Supervises child game servers as real OS processes (stage 2). One [`spawn`] starts a child, reads its
//! stdout/stderr line by line into a recent-log ring (and a broadcast for live tails), detects a readiness marker
//! to move `Starting -> Running`, forwards console lines to the child's stdin, stops it gracefully (a console
//! command, then SIGKILL after a timeout), and — on an unexpected exit — restarts it with capped exponential
//! backoff until a retry limit, after which it is `Failed`. A clean stop ends in `Stopped`.
//!
//! The supervisor is an actor: a background task owns the child; callers hold a [`ProcessHandle`] and talk to it
//! over channels, so there is no shared mutable process state to race on. [`ProcessManager`] keeps a handle per
//! [`ServerId`].

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use systematic_api::{Error, Result, ServerId, ServerState};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tracing::{debug, info, warn};

/// How to launch, recognise-ready, and stop one child process.
#[derive(Clone, Debug)]
pub struct LaunchSpec {
    /// The executable (e.g. "java").
    pub program: String,
    pub args: Vec<String>,
    /// Working directory for the child (its server folder).
    pub work_dir: PathBuf,
    pub env: Vec<(String, String)>,
    /// A stdout/stderr substring that means "ready" (e.g. Paper's `Done (`). None = ready as soon as it starts.
    pub ready_marker: Option<String>,
    /// A line written to the child's stdin to ask it to stop (e.g. `stop`). None = go straight to a kill.
    pub stop_command: Option<String>,
    /// How long to wait after the stop command before force-killing.
    pub stop_timeout: Duration,
    /// How many recent output lines to keep for `recent_logs`.
    pub log_history: usize,
}

impl LaunchSpec {
    pub fn new(program: impl Into<String>, work_dir: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            work_dir: work_dir.into(),
            env: Vec::new(),
            ready_marker: None,
            stop_command: Some("stop".to_string()),
            stop_timeout: Duration::from_secs(30),
            log_history: 200,
        }
    }
    pub fn args<I: IntoIterator<Item = S>, S: Into<String>>(mut self, args: I) -> Self {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }
    pub fn ready_marker(mut self, m: impl Into<String>) -> Self {
        self.ready_marker = Some(m.into());
        self
    }
    pub fn stop_command(mut self, c: Option<String>) -> Self {
        self.stop_command = c;
        self
    }
    pub fn stop_timeout(mut self, d: Duration) -> Self {
        self.stop_timeout = d;
        self
    }
}

/// Automatic-restart behaviour after an unexpected exit.
#[derive(Clone, Copy, Debug)]
pub struct RestartPolicy {
    pub enabled: bool,
    /// Max consecutive restart attempts before giving up (`Failed`).
    pub max_retries: u32,
    /// First backoff delay; doubles each attempt up to `backoff_max`.
    pub backoff_initial: Duration,
    pub backoff_max: Duration,
    /// If the process ran at least this long before dying, the retry counter resets (it was "stable").
    pub stable_after: Duration,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            max_retries: 5,
            backoff_initial: Duration::from_secs(2),
            backoff_max: Duration::from_secs(60),
            stable_after: Duration::from_secs(60),
        }
    }
}

impl RestartPolicy {
    /// A policy that never restarts (for one-shot/manual processes and tests).
    pub fn never() -> Self {
        Self {
            enabled: false,
            ..Self::default()
        }
    }
}

enum Cmd {
    Line(String),
    Stop(oneshot::Sender<()>),
}

/// A handle to one supervised process. Cloneable; dropping the last clone requests a stop.
#[derive(Clone)]
pub struct ProcessHandle {
    tx: mpsc::Sender<Cmd>,
    status: watch::Receiver<ServerState>,
    logs: broadcast::Sender<String>,
    recent: Arc<Mutex<VecDeque<String>>>,
    pid: Arc<Mutex<Option<u32>>>,
}

impl ProcessHandle {
    /// The current lifecycle state.
    pub fn status(&self) -> ServerState {
        *self.status.borrow()
    }

    /// The child PID, if a process is currently running.
    pub fn pid(&self) -> Option<u32> {
        *self.pid.lock().unwrap()
    }

    /// Sends a line to the child's stdin (e.g. a server console command). Ok even if buffered; errors only if the
    /// supervisor is gone.
    pub async fn send_line(&self, line: impl Into<String>) -> Result<()> {
        self.tx
            .send(Cmd::Line(line.into()))
            .await
            .map_err(|_| Error::Config("process supervisor is gone".into()))
    }

    /// Requests a graceful stop and waits for the process to be down.
    pub async fn stop(&self) -> Result<()> {
        let (ack, rx) = oneshot::channel();
        if self.tx.send(Cmd::Stop(ack)).await.is_err() {
            return Ok(()); // already gone
        }
        let _ = rx.await;
        Ok(())
    }

    /// The most recent output lines (up to `log_history`).
    pub fn recent_logs(&self) -> Vec<String> {
        self.recent.lock().unwrap().iter().cloned().collect()
    }

    /// Subscribes to live output lines.
    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.logs.subscribe()
    }

    /// Waits until the process reaches `want` (or any later terminal state), bounded by `timeout`.
    /// Returns the state observed; `false`-ish callers can compare it.
    pub async fn wait_until(&self, want: ServerState, timeout: Duration) -> ServerState {
        let mut rx = self.status.clone();
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let cur = *rx.borrow_and_update();
            if cur == want || cur.is_failure() || cur == ServerState::Stopped {
                return cur;
            }
            if tokio::time::timeout_at(deadline, rx.changed())
                .await
                .is_err()
            {
                return *rx.borrow();
            }
        }
    }
}

/// Spawns a supervised process and returns its handle. The child starts immediately.
pub fn spawn(id: ServerId, spec: LaunchSpec, policy: RestartPolicy) -> ProcessHandle {
    let (tx, rx) = mpsc::channel::<Cmd>(64);
    let (status_tx, status_rx) = watch::channel(ServerState::Starting);
    let (log_tx, _) = broadcast::channel::<String>(256);
    let recent = Arc::new(Mutex::new(VecDeque::with_capacity(spec.log_history)));
    let pid = Arc::new(Mutex::new(None));

    let actor = Supervisor {
        id,
        spec,
        policy,
        status: Arc::new(status_tx),
        logs: log_tx.clone(),
        recent: recent.clone(),
        pid: pid.clone(),
    };
    tokio::spawn(actor.run(rx));

    ProcessHandle {
        tx,
        status: status_rx,
        logs: log_tx,
        recent,
        pid,
    }
}

struct Supervisor {
    id: ServerId,
    spec: LaunchSpec,
    policy: RestartPolicy,
    status: Arc<watch::Sender<ServerState>>,
    logs: broadcast::Sender<String>,
    recent: Arc<Mutex<VecDeque<String>>>,
    pid: Arc<Mutex<Option<u32>>>,
}

impl Supervisor {
    fn set(&self, state: ServerState) {
        let _ = self.status.send(state);
    }

    async fn run(self, mut cmd_rx: mpsc::Receiver<Cmd>) {
        let mut attempt: u32 = 0;
        loop {
            self.set(ServerState::Starting);
            let mut child = match self.launch() {
                Ok(c) => c,
                Err(e) => {
                    warn!(server = %self.id, "не удалось запустить процесс: {e}");
                    self.set(ServerState::Failed);
                    return;
                }
            };
            *self.pid.lock().unwrap() = child.id();
            info!(server = %self.id, pid = ?child.id(), "процесс запущен");

            // Readers forward output and flip to Running on the readiness marker.
            self.attach_readers(&mut child);
            if self.spec.ready_marker.is_none() {
                self.set(ServerState::Running);
            }

            let started = Instant::now();
            let mut stdin = child.stdin.take();

            // Running loop: wait for exit, or a command (stop / line).
            let exit = loop {
                tokio::select! {
                    res = child.wait() => break res,
                    cmd = cmd_rx.recv() => match cmd {
                        Some(Cmd::Line(line)) => {
                            if let Some(si) = stdin.as_mut() {
                                let _ = si.write_all(line.as_bytes()).await;
                                let _ = si.write_all(b"\n").await;
                                let _ = si.flush().await;
                            }
                        }
                        // None (handle dropped) or an explicit Stop: shut the child down and finish.
                        other => {
                            let ack = match other {
                                Some(Cmd::Stop(a)) => Some(a),
                                _ => None,
                            };
                            self.set(ServerState::Stopping);
                            self.graceful_stop(&mut child, &mut stdin).await;
                            *self.pid.lock().unwrap() = None;
                            self.set(ServerState::Stopped);
                            if let Some(a) = ack {
                                let _ = a.send(());
                            }
                            info!(server = %self.id, "процесс остановлен");
                            return;
                        }
                    }
                }
            };
            *self.pid.lock().unwrap() = None;

            // Unexpected exit: crash handling + restart policy.
            let code = exit.ok().and_then(|s| s.code());
            warn!(server = %self.id, ?code, "процесс завершился неожиданно");
            if started.elapsed() >= self.policy.stable_after {
                attempt = 0; // it ran long enough to count as stable; reset the retry budget
            }
            if !self.policy.enabled || attempt >= self.policy.max_retries {
                self.set(if self.policy.enabled {
                    ServerState::Failed
                } else {
                    ServerState::Crashed
                });
                return;
            }
            self.set(ServerState::Starting); // restarting, not a terminal crash
            let backoff = self.backoff(attempt);
            attempt += 1;
            info!(server = %self.id, attempt, ?backoff, "перезапуск после сбоя");
            // Wait the backoff, but let a Stop during the wait cancel the restart.
            tokio::select! {
                _ = tokio::time::sleep(backoff) => {}
                cmd = cmd_rx.recv() => match cmd {
                    Some(Cmd::Stop(a)) => {
                        self.set(ServerState::Stopped);
                        let _ = a.send(());
                        return;
                    }
                    None => {
                        self.set(ServerState::Stopped);
                        return;
                    }
                    Some(Cmd::Line(_)) => {} // ignore console input while waiting to restart
                }
            }
        }
    }

    fn launch(&self) -> std::io::Result<tokio::process::Child> {
        let mut cmd = Command::new(&self.spec.program);
        cmd.args(&self.spec.args)
            .current_dir(&self.spec.work_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for (k, v) in &self.spec.env {
            cmd.env(k, v);
        }
        cmd.spawn()
    }

    fn attach_readers(&self, child: &mut tokio::process::Child) {
        if let Some(out) = child.stdout.take() {
            self.pump(out);
        }
        if let Some(err) = child.stderr.take() {
            self.pump(err);
        }
    }

    fn pump<R>(&self, reader: R)
    where
        R: tokio::io::AsyncRead + Unpin + Send + 'static,
    {
        let status = self.status.clone();
        let marker = self.spec.ready_marker.clone();
        let logs = self.logs.clone();
        let recent = self.recent.clone();
        let history = self.spec.log_history.max(1);
        let id = self.id.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                {
                    let mut buf = recent.lock().unwrap();
                    if buf.len() == history {
                        buf.pop_front();
                    }
                    buf.push_back(line.clone());
                }
                let _ = logs.send(line.clone());
                debug!(server = %id, "{line}");
                if let Some(m) = &marker {
                    if line.contains(m.as_str()) && *status.borrow() == ServerState::Starting {
                        let _ = status.send(ServerState::Running);
                    }
                }
            }
        });
    }

    async fn graceful_stop(
        &self,
        child: &mut tokio::process::Child,
        stdin: &mut Option<tokio::process::ChildStdin>,
    ) {
        if let (Some(cmd), Some(si)) = (&self.spec.stop_command, stdin.as_mut()) {
            let _ = si.write_all(cmd.as_bytes()).await;
            let _ = si.write_all(b"\n").await;
            let _ = si.flush().await;
            if tokio::time::timeout(self.spec.stop_timeout, child.wait())
                .await
                .is_ok()
            {
                return;
            }
            warn!(server = %self.id, "грейсфул-стоп не успел — убиваю процесс");
        }
        let _ = child.start_kill();
        let _ = child.wait().await;
    }

    fn backoff(&self, attempt: u32) -> Duration {
        let factor = 2u32.saturating_pow(attempt);
        let d = self.policy.backoff_initial.saturating_mul(factor);
        d.min(self.policy.backoff_max)
    }
}

/// Keeps a supervised process per microserver.
#[derive(Default)]
pub struct ProcessManager {
    handles: HashMap<ServerId, ProcessHandle>,
}

impl ProcessManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts `id` from `spec`/`policy`. Errors if it is already live.
    pub fn start(&mut self, id: ServerId, spec: LaunchSpec, policy: RestartPolicy) -> Result<()> {
        if let Some(h) = self.handles.get(&id) {
            if h.status().is_live() {
                return Err(Error::Config(format!("{id} уже запущен")));
            }
        }
        self.handles.insert(id.clone(), spawn(id, spec, policy));
        Ok(())
    }

    pub fn handle(&self, id: &ServerId) -> Option<&ProcessHandle> {
        self.handles.get(id)
    }

    /// Live state of `id`, or `Stopped` when unknown.
    pub fn state(&self, id: &ServerId) -> ServerState {
        self.handles
            .get(id)
            .map(|h| h.status())
            .unwrap_or(ServerState::Stopped)
    }

    /// Live state of `id` only if the manager has ever started it.
    pub fn state_if_known(&self, id: &ServerId) -> Option<ServerState> {
        self.handles.get(id).map(|h| h.status())
    }

    /// Recent output lines of `id`, if known.
    pub fn recent_logs(&self, id: &ServerId) -> Option<Vec<String>> {
        self.handles.get(id).map(|h| h.recent_logs())
    }

    pub async fn stop(&self, id: &ServerId) -> Result<()> {
        if let Some(h) = self.handles.get(id) {
            h.stop().await?;
        }
        Ok(())
    }

    pub async fn send_line(&self, id: &ServerId, line: impl Into<String>) -> Result<()> {
        match self.handles.get(id) {
            Some(h) => h.send_line(line).await,
            None => Err(Error::UnknownServer(id.to_string())),
        }
    }

    /// Stops every live process (used on Systematic shutdown).
    pub async fn stop_all(&self) {
        for (id, h) in &self.handles {
            if h.status().is_live() {
                info!(server = %id, "останавливаю при завершении Systematic");
                let _ = h.stop().await;
            }
        }
    }

    pub fn live_count(&self) -> usize {
        self.handles
            .values()
            .filter(|h| h.status().is_live())
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> ServerId {
        ServerId::new(s).unwrap()
    }

    // A shell "server": prints READY, then reads stdin and exits 0 on "stop", exits 7 on "die".
    fn shell_server() -> LaunchSpec {
        LaunchSpec::new("sh", std::env::temp_dir())
            .args([
                "-c",
                "echo READY; while IFS= read -r l; do \
                   if [ \"$l\" = stop ]; then exit 0; fi; \
                   if [ \"$l\" = die ]; then exit 7; fi; \
                 done",
            ])
            .ready_marker("READY")
            .stop_command(Some("stop".into()))
            .stop_timeout(Duration::from_secs(3))
    }

    #[tokio::test]
    async fn starts_runs_and_stops_cleanly() {
        let h = spawn(id("lobby"), shell_server(), RestartPolicy::never());
        assert_eq!(
            h.wait_until(ServerState::Running, Duration::from_secs(5))
                .await,
            ServerState::Running
        );
        assert!(h.pid().is_some());
        assert!(h.recent_logs().iter().any(|l| l == "READY"));
        h.stop().await.unwrap();
        assert_eq!(h.status(), ServerState::Stopped);
        assert!(h.pid().is_none());
    }

    #[tokio::test]
    async fn unexpected_exit_without_restart_is_crashed() {
        let h = spawn(id("x"), shell_server(), RestartPolicy::never());
        h.wait_until(ServerState::Running, Duration::from_secs(5))
            .await;
        h.send_line("die").await.unwrap();
        assert_eq!(
            h.wait_until(ServerState::Crashed, Duration::from_secs(5))
                .await,
            ServerState::Crashed
        );
    }

    #[tokio::test]
    async fn always_crashing_reaches_failed_after_retries() {
        let spec = LaunchSpec::new("sh", std::env::temp_dir()).args(["-c", "exit 1"]);
        let policy = RestartPolicy {
            enabled: true,
            max_retries: 2,
            backoff_initial: Duration::from_millis(20),
            backoff_max: Duration::from_millis(40),
            stable_after: Duration::from_secs(3600),
        };
        let h = spawn(id("loop"), spec, policy);
        assert_eq!(
            h.wait_until(ServerState::Failed, Duration::from_secs(5))
                .await,
            ServerState::Failed
        );
    }

    #[tokio::test]
    async fn no_marker_means_running_immediately_and_manager_tracks() {
        let spec = LaunchSpec::new("sh", std::env::temp_dir())
            .args([
                "-c",
                "while IFS= read -r l; do [ \"$l\" = stop ] && exit 0; done",
            ])
            .stop_command(Some("stop".into()));
        let mut mgr = ProcessManager::new();
        mgr.start(id("a"), spec, RestartPolicy::never()).unwrap();
        // No marker => Running shortly after spawn.
        let h = mgr.handle(&id("a")).unwrap().clone();
        assert_eq!(
            h.wait_until(ServerState::Running, Duration::from_secs(5))
                .await,
            ServerState::Running
        );
        assert_eq!(mgr.live_count(), 1);
        assert!(mgr
            .start(
                id("a"),
                LaunchSpec::new("sh", std::env::temp_dir()),
                RestartPolicy::never()
            )
            .is_err());
        mgr.stop_all().await;
        assert_eq!(h.status(), ServerState::Stopped);
    }
}
