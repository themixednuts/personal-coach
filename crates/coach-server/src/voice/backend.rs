//! Where Hex answers, behind one small trait ([`SpeechToText`]).
//!
//! - [`Embedded`]: coach-server spawns `hex service --embedded` as its own child. The child gets
//!   a cleared environment (only `PATH`, `SystemRoot`, `APPDATA`, `LOCALAPPDATA`, `TEMP`, `TMP`,
//!   `HOME`), so diagnostic flags such as `TRANSCRIBE_DUMP_DIR` or `HEX_RETAIN_DICTATION_AUDIO`
//!   can never reach it. Its stdin is the lease. The first `ready` JSON line on stdout (within
//!   30 s) must name a loopback URL, API version 2 and the child's own pid. It closes after 15
//!   idle minutes (stdin closed, killed after 5 s), and is respawned on the next use.
//! - [`App`]: the running Hex desktop app's local API, found through its owner-only discovery
//!   file (`%APPDATA%\hex\local-api.json`), read fresh on every use because the port and token
//!   change when Hex restarts. We never start, stop or reconfigure the owner's app.
//! - [`Auto`]: the embedded child first; the app when the child can't start.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, ChildStdin, Command},
    sync::Mutex,
};

use super::hex::{Endpoint, HexClient, HexError, Secret, loopback_url};

const READY_DEADLINE: Duration = Duration::from_secs(30);
pub const IDLE_CLOSE: Duration = Duration::from_secs(15 * 60);
const KILL_GRACE: Duration = Duration::from_secs(5);
const KEPT_ENV: &[&str] = &[
    "PATH",
    "SystemRoot",
    "SYSTEMROOT",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "HOME",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BackendKind {
    HexEmbedded,
    HexApp,
}

/// Why voice can't work right now; `state` is what `/v1/voice/status` reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unavailable {
    pub state: &'static str,
    pub reason: String,
}

fn unavailable(state: &'static str, reason: impl Into<String>) -> Unavailable {
    Unavailable {
        state,
        reason: reason.into(),
    }
}

fn not_installed() -> Unavailable {
    unavailable(
        "notInstalled",
        "Voice needs Hex on your PC. Install it from anoma.ly/hex.",
    )
}

fn not_running() -> Unavailable {
    unavailable("hexNotRunning", "Voice needs Hex running on your PC.")
}

fn unsupported() -> Unavailable {
    unavailable(
        "unsupported",
        "This Hex version can't transcribe for other apps yet.",
    )
}

pub struct Connection {
    pub backend: BackendKind,
    pub endpoint: Endpoint,
}

pub trait SpeechToText: Send + Sync + 'static {
    /// A live endpoint, starting the embedded child if needed. Never downloads anything.
    fn connect(&self) -> BoxFuture<'_, Result<Connection, Unavailable>>;
    /// A request through this backend hung: drop what can be dropped (the embedded child).
    fn reset(&self) -> BoxFuture<'_, ()>;
}

// ---- Embedded child ----

/// How to start the child. Production: Hex's executable with `service --embedded`.
#[derive(Clone, Debug)]
pub struct HexCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Added after the environment is cleared (tests only).
    pub extra_env: Vec<(String, String)>,
}

/// The variables the child keeps from `base`; everything else is dropped.
pub fn child_env(base: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    base.into_iter()
        .filter(|(name, _)| KEPT_ENV.iter().any(|kept| kept.eq_ignore_ascii_case(name)))
        .collect()
}

/// Hex's real executable: `COACH_HEX_PATH`; else the installed version under `%APPDATA%\hex`
/// (the `bin\hex.com` shim would start a different process, so its pid wouldn't match); else
/// `hex` on `PATH`.
pub fn find_hex() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("COACH_HEX_PATH").map(PathBuf::from) {
        return path.is_file().then_some(path);
    }
    if let Some(root) = std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("hex"))
        && let Ok(version) = std::fs::read_to_string(root.join("current-version"))
    {
        let exe = root.join("versions").join(version.trim()).join("hex.exe");
        if exe.is_file() {
            return Some(exe);
        }
    }
    let names: &[&str] = if cfg!(windows) {
        &["hex.exe"]
    } else {
        &["hex"]
    };
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
            .find(|candidate| candidate.is_file())
    })
}

struct Running {
    child: Child,
    stdin: Option<ChildStdin>,
    endpoint: Endpoint,
    last_used: Instant,
}

impl Running {
    async fn close(mut self) {
        drop(self.stdin.take());
        if tokio::time::timeout(KILL_GRACE, self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
    }
}

pub struct Embedded {
    command: HexCommand,
    running: Mutex<Option<Running>>,
}

impl Embedded {
    pub fn new(command: HexCommand) -> Arc<Self> {
        let embedded = Arc::new(Self {
            command,
            running: Mutex::new(None),
        });
        // Close the child after 15 idle minutes; it is respawned on the next use.
        let weak = Arc::downgrade(&embedded);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    let Some(this) = weak.upgrade() else { break };
                    this.close_if_idle(IDLE_CLOSE).await;
                }
            });
        }
        embedded
    }

    pub async fn close_if_idle(&self, idle: Duration) {
        let mut slot = self.running.lock().await;
        if slot.as_ref().is_some_and(|r| r.last_used.elapsed() >= idle)
            && let Some(running) = slot.take()
        {
            running.close().await;
        }
    }

    #[cfg(test)]
    pub async fn running_pid(&self) -> Option<u32> {
        self.running
            .lock()
            .await
            .as_ref()
            .and_then(|r| r.child.id())
    }

    async fn spawn(&self) -> Result<Running, Unavailable> {
        let mut command = Command::new(&self.command.program);
        command
            .args(&self.command.args)
            .env_clear()
            .envs(child_env(std::env::vars()))
            .envs(self.command.extra_env.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = command.spawn().map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => not_installed(),
            _ => unavailable("unavailable", "Hex's transcription service couldn't start."),
        })?;
        let pid = child.id();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or_else(|| {
            unavailable("unavailable", "Hex's transcription service couldn't start.")
        })?;
        let mut lines = BufReader::new(stdout).lines();
        let read = tokio::time::timeout(READY_DEADLINE, async {
            // The ready line is the first JSON object with `"type": "ready"`.
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(value) = serde_json::from_str::<Value>(&line)
                    && value["type"] == "ready"
                {
                    return Some(value);
                }
            }
            None
        })
        .await;
        let ready = match read {
            Ok(Some(ready)) => ready,
            Ok(None) => {
                let _ = child.kill().await;
                return Err(unsupported());
            }
            Err(_) => {
                let _ = child.kill().await;
                return Err(unavailable(
                    "unavailable",
                    "Hex's transcription service didn't start within 30 seconds.",
                ));
            }
        };
        let url = ready["url"].as_str().unwrap_or_default().to_owned();
        let valid = ready["apiVersion"] == "2"
            && loopback_url(&url)
            && ready["pid"]
                .as_u64()
                .zip(pid)
                .is_some_and(|(said, ours)| said == u64::from(ours));
        let Some(token) = ready["token"].as_str().filter(|t| !t.is_empty() && valid) else {
            let _ = child.kill().await;
            return Err(unsupported());
        };
        // Keep draining stdout so the child never blocks on a full pipe.
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        Ok(Running {
            endpoint: Endpoint {
                url,
                token: Secret::new(token.to_owned()),
            },
            child,
            stdin,
            last_used: Instant::now(),
        })
    }
}

impl SpeechToText for Embedded {
    fn connect(&self) -> BoxFuture<'_, Result<Connection, Unavailable>> {
        Box::pin(async move {
            let mut slot = self.running.lock().await;
            if let Some(running) = slot.as_mut() {
                if matches!(running.child.try_wait(), Ok(None)) {
                    running.last_used = Instant::now();
                    return Ok(Connection {
                        backend: BackendKind::HexEmbedded,
                        endpoint: running.endpoint.clone(),
                    });
                }
                *slot = None;
            }
            let running = self.spawn().await?;
            let endpoint = running.endpoint.clone();
            *slot = Some(running);
            Ok(Connection {
                backend: BackendKind::HexEmbedded,
                endpoint,
            })
        })
    }

    fn reset(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Some(running) = self.running.lock().await.take() {
                running.close().await;
            }
        })
    }
}

// ---- Running desktop app ----

pub struct App {
    pub discovery: PathBuf,
    pub client: HexClient,
}

pub fn default_discovery() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("hex").join("local-api.json"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|d| d.join("hex").join("local-api.json"))
    }
}

/// The discovery file's endpoint: `url` (or `port`) and `token`, API version 2.
fn read_discovery(path: &Path) -> Result<Endpoint, Unavailable> {
    let text = std::fs::read_to_string(path).map_err(|_| not_running())?;
    let value: Value = serde_json::from_str(&text).map_err(|_| unsupported())?;
    if value["apiVersion"] != "2" {
        return Err(unsupported());
    }
    let url = match (value["url"].as_str(), value["port"].as_u64()) {
        (Some(url), _) => url.to_owned(),
        (None, Some(port)) => format!("http://127.0.0.1:{port}"),
        _ => return Err(unsupported()),
    };
    let token = value["token"]
        .as_str()
        .filter(|t| !t.is_empty())
        .ok_or_else(unsupported)?;
    if !loopback_url(&url) {
        return Err(unsupported());
    }
    Ok(Endpoint {
        url,
        token: Secret::new(token.to_owned()),
    })
}

impl SpeechToText for App {
    fn connect(&self) -> BoxFuture<'_, Result<Connection, Unavailable>> {
        Box::pin(async move {
            let endpoint = read_discovery(&self.discovery)?;
            let client = self.client.clone();
            let probe = endpoint.clone();
            let health = tokio::task::spawn_blocking(move || client.health(&probe))
                .await
                .map_err(|_| not_running())?;
            match health {
                Ok(health) if health.api_version == "2" => Ok(Connection {
                    backend: BackendKind::HexApp,
                    endpoint,
                }),
                Ok(_) | Err(HexError::Unsupported) => Err(unsupported()),
                Err(HexError::Unauthorized) => Err(unavailable(
                    "unavailable",
                    "Hex's local API refused the saved credentials. Restart Hex.",
                )),
                Err(_) => Err(not_running()),
            }
        })
    }

    fn reset(&self) -> BoxFuture<'_, ()> {
        // Never stop the owner's app; a stuck request just times out.
        Box::pin(async {})
    }
}

// ---- Auto ----

pub struct Auto {
    pub embedded: Option<Arc<Embedded>>,
    pub app: App,
}

impl SpeechToText for Auto {
    fn connect(&self) -> BoxFuture<'_, Result<Connection, Unavailable>> {
        Box::pin(async move {
            let embedded = match &self.embedded {
                Some(embedded) => match embedded.connect().await {
                    Ok(connection) => return Ok(connection),
                    Err(error) => Some(error),
                },
                None => None,
            };
            match (self.app.connect().await, embedded) {
                (Ok(connection), _) => Ok(connection),
                // No executable and no running app.
                (Err(app), None) if app.state == "hexNotRunning" => Err(not_installed()),
                (Err(app), None) => Err(app),
                (Err(_), Some(embedded)) => Err(embedded),
            }
        })
    }

    fn reset(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Some(embedded) = &self.embedded {
                embedded.reset().await;
            }
        })
    }
}

/// Voice turned off on the server (`COACH_VOICE_BACKEND=off`).
pub struct Off;

impl SpeechToText for Off {
    fn connect(&self) -> BoxFuture<'_, Result<Connection, Unavailable>> {
        Box::pin(async {
            Err(unavailable(
                "disabled",
                "Voice is turned off on this server.",
            ))
        })
    }

    fn reset(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_child_keeps_only_the_listed_variables() {
        let base = [
            ("PATH", "C:\\bin"),
            ("SystemRoot", "C:\\Windows"),
            ("APPDATA", "C:\\a"),
            ("TRANSCRIBE_DUMP_DIR", "C:\\dump"),
            ("HEX_RETAIN_DICTATION_AUDIO", "1"),
            ("COACH_DB_PATH", "x"),
            ("Temp", "C:\\t"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()));
        let kept: Vec<String> = child_env(base).into_iter().map(|(k, _)| k).collect();
        assert_eq!(kept, ["PATH", "SystemRoot", "APPDATA", "Temp"]);
    }
}
