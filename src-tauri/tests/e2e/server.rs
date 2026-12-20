//! Boots a real server, waits for it and stops it.

use super::jars::cache_dir;
use super::protocol::{rcon_command, slp_version};
use std::io::{BufRead, BufReader, Read};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Resolves a usable `java` executable, or `None` when the host has no JVM
/// configured for the matrix (the caller decides skip vs. fail).
pub(super) fn java_executable() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("MSERVE_E2E_JAVA") {
        let path = PathBuf::from(explicit);
        if path.exists() {
            return Some(path);
        }
    }
    if let Ok(home) = std::env::var("JAVA_HOME") {
        let exe = if cfg!(windows) { "java.exe" } else { "java" };
        let path = PathBuf::from(home).join("bin").join(exe);
        if path.exists() {
            return Some(path);
        }
    }
    None
}

/// Parses the major version out of `java -version` text (stderr), handling both
/// the modern (`"21.0.3"`) and legacy (`"1.8.0_401"`) version schemes.
pub(super) fn parse_java_major(text: &str) -> Option<u32> {
    let start = text.find("version \"")? + "version \"".len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    let version = &rest[..end];
    let first: u32 = version.split(['.', '_']).next()?.parse().ok()?;
    if first == 1 {
        // 1.8-style → the real major is the second component.
        version.split('.').nth(1)?.parse().ok()
    } else {
        Some(first)
    }
}

/// Runs `java -version` and returns the host JVM's major version.
pub(super) fn java_major(java: &Path) -> Option<u32> {
    let output = Command::new(java).arg("-version").output().ok()?;
    // `java -version` writes to stderr on every mainstream JVM.
    parse_java_major(&String::from_utf8_lossy(&output.stderr))
}

pub(super) fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("bind ephemeral port")
        .local_addr()
        .unwrap()
        .port()
}

pub(super) struct RunningServer {
    pub(super) child: Child,
    pub(super) dir: PathBuf,
    game_port: u16,
    rcon_port: u16,
    rcon_password: String,
    logs: Arc<Mutex<String>>,
}

/// A server directory with eula + server.properties written, not started yet.
pub(super) struct ServerDir {
    pub(super) dir: PathBuf,
    pub(super) game_port: u16,
    pub(super) rcon_port: u16,
    pub(super) rcon_password: String,
}

impl RunningServer {
    /// Everything the server printed so far.
    pub(super) fn logs(&self) -> String {
        self.logs
            .lock()
            .map(|logs| logs.clone())
            .unwrap_or_default()
    }

    /// Sends one command over RCON.
    pub(super) fn rcon(&self, command: &str) -> Option<String> {
        rcon_command(self.rcon_port, &self.rcon_password, command)
    }

    /// Heuristic: did the server refuse to boot because the host JVM is too old for
    /// this jar? Covers both the raw JVM signal (`UnsupportedClassVersionError`) and
    /// providers like Paper that run their own pre-flight Java check and exit with a
    /// friendly message instead of letting the class loader throw.
    pub(super) fn java_too_old(&self) -> bool {
        self.logs
            .lock()
            .map(|logs| {
                let lower = logs.to_ascii_lowercase();
                lower.contains("unsupportedclassversionerror")
                    || lower.contains("class file version")
                    || lower.contains("requires running the server with java")
                    || (lower.contains("requires")
                        && lower.contains("java")
                        && (lower.contains("or above") || lower.contains("or newer")))
            })
            .unwrap_or(false)
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        // Never leave a stray JVM behind, even on a failed assertion.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Drains a child stream into a shared log buffer on its own thread, echoing each
/// line with a `[case]` prefix so `--nocapture` stays readable and the server's
/// stdout never bleeds into (or reads from) the test's console.
fn spawn_drain<R: Read + Send + 'static>(reader: R, logs: Arc<Mutex<String>>, case: String) {
    std::thread::spawn(move || {
        let mut buf = BufReader::new(reader);
        let mut line = String::new();
        loop {
            line.clear();
            match buf.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    eprint!("[{case}] {line}");
                    if let Ok(mut logs) = logs.lock() {
                        logs.push_str(&line);
                    }
                }
            }
        }
    });
}

/// Writes eula + server.properties (with loopback RCON, offline mode, the chosen
/// ports) and spawns the JVM. Mirrors how mserve provisions a server. stdin is
/// null and stdout/stderr are captured, so the server can never touch the console.
pub(super) fn boot_server(java: &Path, jar: &Path, case: &str) -> RunningServer {
    spawn_server(java, jar, prepare_server_dir(case, ""), case)
}

/// Writes eula + server.properties (plus `extra_properties` lines) into a fresh
/// run directory with free ports.
pub(super) fn prepare_server_dir(case: &str, extra_properties: &str) -> ServerDir {
    let dir = cache_dir().join(format!("run-{case}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create run dir");

    let game_port = free_port();
    let rcon_port = free_port();
    let rcon_password = "e2e-secret".to_string();

    std::fs::write(dir.join("eula.txt"), "eula=true\n").expect("write eula");
    std::fs::write(
        dir.join("server.properties"),
        format!(
            "server-port={game_port}\n\
             online-mode=false\n\
             enable-rcon=true\n\
             rcon.port={rcon_port}\n\
             rcon.password={rcon_password}\n\
             max-players=5\n\
             spawn-protection=0\n\
             {extra_properties}"
        ),
    )
    .expect("write server.properties");

    // Velocity ignores server.properties — it binds the port from velocity.toml.
    // Pin it to our ephemeral port so the online probe and
    // SLP target the address the proxy actually listens on. Non-proxy servers
    // simply ignore this file. Velocity migrates a stale config-version in place,
    // preserving `bind`, so this stays correct across Velocity releases.
    std::fs::write(
        dir.join("velocity.toml"),
        format!(
            "config-version = \"2.7\"\n\
             bind = \"0.0.0.0:{game_port}\"\n\
             motd = \"e2e\"\n\
             show-max-players = 5\n\
             online-mode = false\n\
             player-info-forwarding-mode = \"none\"\n"
        ),
    )
    .expect("write velocity.toml");

    ServerDir {
        dir,
        game_port,
        rcon_port,
        rcon_password,
    }
}

/// Starts the JVM in `server` (stdin null, output captured into the log).
pub(super) fn spawn_server(
    java: &Path,
    jar: &Path,
    server: ServerDir,
    case: &str,
) -> RunningServer {
    let ServerDir {
        dir,
        game_port,
        rcon_port,
        rcon_password,
    } = server;
    let mut child = Command::new(java)
        .current_dir(&dir)
        .args(["-Xmx1G", "-Xms512M", "-jar"])
        .arg(jar)
        .arg("nogui")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn jvm");

    let logs = Arc::new(Mutex::new(String::new()));
    if let Some(stdout) = child.stdout.take() {
        spawn_drain(stdout, Arc::clone(&logs), case.to_string());
    }
    if let Some(stderr) = child.stderr.take() {
        spawn_drain(stderr, Arc::clone(&logs), case.to_string());
    }

    RunningServer {
        child,
        dir,
        game_port,
        rcon_port,
        rcon_password,
        logs,
    }
}

/// The three ways a boot can end: the server answered Server-List-Ping (truly
/// serving, not merely a bound socket), the process died first, or the deadline
/// passed.
pub(super) enum Boot {
    Ready(String),
    Exited,
    Timeout,
}

/// Blocks until the server actually answers Server-List-Ping, the child exits, or
/// the deadline passes. A bare TCP accept is *not* enough — Minecraft binds its
/// listen socket during world-gen, well before it will answer a status ping, so a
/// plain connect probe reports "online" far too early. Polling the real protocol
/// is the authoritative readiness signal (and still catches a fast class-version
/// crash within a couple of seconds via `try_wait`).
pub(super) fn wait_for_online(server: &mut RunningServer, timeout: Duration) -> Boot {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(version) = slp_version(server.game_port) {
            return Boot::Ready(version);
        }
        if let Ok(Some(_)) = server.child.try_wait() {
            return Boot::Exited;
        }
        if Instant::now() >= deadline {
            return Boot::Timeout;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Polls the provider's TPS command(s) over RCON until one yields a numeric reading,
/// the child exits, or the deadline passes. RCON only comes up once the server is
/// fully started, so — like readiness — this needs to retry rather than assume.
pub(super) fn wait_for_tps(
    server: &mut RunningServer,
    commands: &[&str],
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let got = commands.iter().any(|cmd| {
            rcon_command(server.rcon_port, &server.rcon_password, cmd)
                .map(|r| r.chars().any(|c| c.is_ascii_digit()))
                .unwrap_or(false)
        });
        if got {
            return true;
        }
        if let Ok(Some(_)) = server.child.try_wait() {
            return false;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Sends `stop` over RCON and waits for the process to exit, returning whether it
/// stopped gracefully within the deadline.
pub(super) fn graceful_stop(server: &mut RunningServer, timeout: Duration) -> bool {
    let _ = rcon_command(server.rcon_port, &server.rcon_password, "stop");
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match server.child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => std::thread::sleep(Duration::from_millis(500)),
            Err(_) => return false,
        }
    }
    false
}
