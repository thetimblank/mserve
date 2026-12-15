//! OS process plumbing that keeps server processes tied to mserve's own
//! lifetime and lets us act on processes we didn't spawn.
//!
//! * **Job object** (Windows): every child we spawn is assigned to a single
//!   kill-on-close job. If mserve dies for *any* reason — task manager "End
//!   task", a crash, `std::process::exit` — the OS closes the job handle and
//!   terminates every server (and its whole subtree) with it. This is what
//!   guarantees no orphaned `java.exe` keeps squatting on a port after mserve
//!   goes away.
//! * **Process groups + exit hooks** (Unix): every child we spawn gets its own
//!   process group (see [`isolate_in_own_process_group`]) and its pgid is
//!   recorded in a signal-safe registry. An `atexit` hook plus SIGTERM/SIGINT/
//!   SIGHUP handlers SIGKILL every registered group, so a normal quit,
//!   `std::process::exit`, or a `kill <mserve>` never orphans a server. Unlike
//!   the Windows job object this cannot survive `SIGKILL` of mserve itself —
//!   that one case can leave a server running (best-effort, documented).
//! * **Port → PID lookup + tree kill**: for adopted (externally started)
//!   servers we own no `Child` handle, so force-kill resolves the PID that is
//!   actually listening on the server's port and terminates that tree.

#[cfg(any(windows, all(unix, not(target_os = "linux"))))]
use super::core::no_window_command;
use std::io::{self, Read};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Ties `child` to mserve's lifetime. Best-effort: if the job can't be created
/// or the assignment fails we still run the server, we just lose the
/// die-with-the-app guarantee.
#[cfg(windows)]
pub(in crate::app) fn tie_child_to_app_lifetime(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    /// The app-lifetime job handle. Intentionally never closed: the OS closes
    /// it when the mserve process terminates, which is exactly the trigger for
    /// KILL_ON_JOB_CLOSE.
    struct JobHandle(isize);
    // SAFETY: a job object handle is a kernel handle; using it from multiple
    // threads for AssignProcessToJobObject is supported by the API.
    unsafe impl Send for JobHandle {}
    unsafe impl Sync for JobHandle {}

    static APP_JOB: OnceLock<Option<JobHandle>> = OnceLock::new();

    let job = APP_JOB.get_or_init(|| unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            windows_sys::Win32::Foundation::CloseHandle(handle);
            return None;
        }
        Some(JobHandle(handle as isize))
    });

    if let Some(job) = job {
        unsafe {
            AssignProcessToJobObject(job.0 as _, child.as_raw_handle());
        }
    }
}

#[cfg(unix)]
pub(in crate::app) fn tie_child_to_app_lifetime(child: &Child) {
    unix_lifetime::track_process_group(child.id());
}

#[cfg(not(any(windows, unix)))]
pub(in crate::app) fn tie_child_to_app_lifetime(_child: &Child) {}

/// Forgets a reaped child's process group so the exit hooks don't SIGKILL its
/// pgid later, by which time the PID may belong to an unrelated group. No-op on
/// Windows, where the job object tracks live processes itself.
pub(in crate::app) fn release_child_from_app_lifetime(pid: u32) {
    #[cfg(unix)]
    unix_lifetime::untrack_process_group(pid);
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

/// Configures `command` so the spawned child (and everything it spawns) can be
/// signalled as one unit. On Unix this puts the child in its own process group
/// (pgid = its pid), which [`kill_process_tree`] and the exit hooks rely on.
/// No-op on Windows, where the job object plays this role.
pub(in crate::app) fn isolate_in_own_process_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    {
        let _ = command;
    }
}

/// SIGKILLs the child's whole process group on Unix. `Child::kill` only signals
/// the direct process, so anything the server spawned would survive; the child
/// was made its own group leader by [`isolate_in_own_process_group`]. No-op on
/// Windows, where the job object / `taskkill /T` covers the subtree.
pub(in crate::app) fn kill_child_process_group(child: &Child) {
    #[cfg(unix)]
    if let Ok(pgid) = i32::try_from(child.id()) {
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = child;
    }
}

/// Signal-safe registry of the process groups mserve spawned, killed as a whole
/// when mserve exits. Fixed-size atomics only: the cleanup runs inside `atexit`
/// and signal handlers, where allocation and locks are off-limits.
#[cfg(unix)]
mod unix_lifetime {
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    const MAX_TRACKED: usize = 256;
    static TRACKED_PGIDS: [AtomicI32; MAX_TRACKED] = [const { AtomicI32::new(0) }; MAX_TRACKED];
    static HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);

    pub(super) fn track_process_group(pid: u32) {
        install_exit_hooks_once();

        let Ok(pgid) = i32::try_from(pid) else {
            return;
        };

        for slot in &TRACKED_PGIDS {
            let current = slot.load(Ordering::Relaxed);
            // Take an empty slot, or recycle one whose group no longer exists
            // (signal 0 = liveness probe) so long sessions don't exhaust slots.
            let free = current == 0 || (current > 0 && unsafe { libc::kill(-current, 0) } != 0);
            if free
                && slot
                    .compare_exchange(current, pgid, Ordering::SeqCst, Ordering::Relaxed)
                    .is_ok()
            {
                return;
            }
        }
    }

    pub(super) fn untrack_process_group(pid: u32) {
        let Ok(pgid) = i32::try_from(pid) else {
            return;
        };
        for slot in &TRACKED_PGIDS {
            if slot
                .compare_exchange(pgid, 0, Ordering::SeqCst, Ordering::Relaxed)
                .is_ok()
            {
                return;
            }
        }
    }

    /// SIGKILLs every registered process group. Async-signal-safe: touches only
    /// atomics and `kill(2)`.
    extern "C" fn kill_tracked_groups() {
        for slot in &TRACKED_PGIDS {
            let pgid = slot.load(Ordering::Relaxed);
            if pgid > 0 {
                unsafe {
                    libc::kill(-pgid, libc::SIGKILL);
                }
            }
        }
    }

    extern "C" fn terminating_signal_handler(_signal: libc::c_int) {
        kill_tracked_groups();
        unsafe {
            libc::_exit(0);
        }
    }

    fn install_exit_hooks_once() {
        if HOOKS_INSTALLED.swap(true, Ordering::SeqCst) {
            return;
        }
        unsafe {
            libc::atexit(kill_tracked_groups);
            for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                libc::signal(
                    signal,
                    terminating_signal_handler as *const () as libc::sighandler_t,
                );
            }
        }
    }
}

/// Resolves the PID of the process listening on local TCP `port`, if any.
pub(in crate::app) fn pid_listening_on_port(port: u16) -> Option<u32> {
    #[cfg(windows)]
    {
        let output = no_window_command("netstat")
            .args(["-ano", "-p", "TCP"])
            .output()
            .ok()?;
        find_listening_pid_in_netstat(&String::from_utf8_lossy(&output.stdout), port)
    }

    #[cfg(target_os = "linux")]
    {
        let inodes = linux_proc::listening_socket_inodes(port);
        if inodes.is_empty() {
            return None;
        }
        linux_proc::pid_owning_socket_inode(&inodes)
    }

    #[cfg(target_os = "macos")]
    {
        let output = no_window_command("lsof")
            .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-t"])
            .output()
            .ok()?;
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|line| line.trim().parse::<u32>().ok())
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = port;
        None
    }
}

/// Parses `netstat -ano -p TCP` output for the PID listening on `port`.
///
/// The state column ("LISTENING") is localized (e.g. German "ABHÖREN"), so a
/// listener is recognized by its unspecified foreign address instead, which
/// netstat never translates: `0.0.0.0:0` (IPv4) or `[::]:0` (IPv6).
#[cfg_attr(not(windows), allow(dead_code))]
fn find_listening_pid_in_netstat(stdout: &str, port: u16) -> Option<u32> {
    let suffix = format!(":{port}");

    for line in stdout.lines() {
        // "  TCP  0.0.0.0:25565  0.0.0.0:0  LISTENING  12345"
        let columns: Vec<&str> = line.split_whitespace().collect();
        let [proto, local, foreign, _state, pid] = columns.as_slice() else {
            continue;
        };
        if !proto.eq_ignore_ascii_case("TCP") {
            continue;
        }
        if !matches!(*foreign, "0.0.0.0:0" | "[::]:0") {
            continue;
        }
        if local.ends_with(&suffix) {
            return pid.parse::<u32>().ok().filter(|pid| *pid > 4);
        }
    }
    None
}

/// Force-terminates `pid` and its whole child tree. Best-effort.
pub(in crate::app) fn kill_process_tree(pid: u32) -> Result<(), String> {
    #[cfg(windows)]
    {
        let output = no_window_command("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output()
            .map_err(|err| err.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
        }
    }

    #[cfg(unix)]
    {
        let target = i32::try_from(pid).map_err(|_| format!("PID {pid} is out of range."))?;

        // Collect descendants before killing anything — a dead parent reparents
        // its children to init and they'd escape the walk.
        let descendants = descendant_pids(pid);

        unsafe {
            // The group first (covers everything we spawned; pgid == pid), then
            // each process individually for adopted trees that aren't their own
            // group leader.
            libc::kill(-target, libc::SIGKILL);
            for descendant in descendants {
                if let Ok(descendant) = i32::try_from(descendant) {
                    libc::kill(descendant, libc::SIGKILL);
                }
            }
            libc::kill(target, libc::SIGKILL);
        }

        // SIGKILL cannot be blocked; a target that still shows up afterwards is
        // an unreaped zombie, which no longer holds the port. Treat delivery as
        // success — this mirrors the "best-effort" contract of the doc comment.
        Ok(())
    }

    #[cfg(not(any(windows, unix)))]
    {
        let _ = pid;
        Err("Killing a process tree is not supported on this platform.".to_string())
    }
}

/// How an [`output_with_timeout`] run ended.
pub(in crate::app) enum BoundedOutput {
    Finished(Output),
    TimedOut,
}

/// Like `Command::output`, but gives up once `timeout` passes: the child and
/// its whole process tree are killed and [`BoundedOutput::TimedOut`] comes
/// back. stdout/stderr are drained on their own threads so a chatty child
/// can't stall on a full pipe while we wait, and the child is tied to mserve's
/// lifetime so quitting mserve mid-run doesn't orphan it.
pub(in crate::app) fn output_with_timeout(
    command: &mut Command,
    timeout: Duration,
) -> io::Result<BoundedOutput> {
    const POLL_INTERVAL: Duration = Duration::from_millis(100);
    /// How long to wait for the pipes to close after the child exits. Only a
    /// leftover grandchild holding a pipe open needs this; its output is lost.
    const PIPE_GRACE: Duration = Duration::from_secs(5);

    isolate_in_own_process_group(command);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let pid = child.id();
    tie_child_to_app_lifetime(&child);
    let stdout = drain_pipe(child.stdout.take());
    let stderr = drain_pipe(child.stderr.take());

    let deadline = Instant::now() + timeout;
    let status = loop {
        let wait_error = match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => None,
            Err(err) => Some(err),
        };
        let now = Instant::now();
        if wait_error.is_some() || now >= deadline {
            // The tree kill covers anything the child spawned (taskkill /T on
            // Windows, the process group on Unix); `Child::kill` is the
            // fallback for the direct child. The reader threads are dropped,
            // not joined, so a stray grandchild holding a pipe can't block us.
            let _ = kill_process_tree(pid);
            let _ = child.kill();
            let _ = child.wait();
            release_child_from_app_lifetime(pid);
            return match wait_error {
                Some(err) => Err(err),
                None => Ok(BoundedOutput::TimedOut),
            };
        }
        thread::sleep(POLL_INTERVAL.min(deadline - now));
    };
    release_child_from_app_lifetime(pid);

    let collect =
        |reader: mpsc::Receiver<Vec<u8>>| reader.recv_timeout(PIPE_GRACE).unwrap_or_default();
    Ok(BoundedOutput::Finished(Output {
        status,
        stdout: collect(stdout),
        stderr: collect(stderr),
    }))
}

/// Reads `pipe` to the end on its own thread and sends the bytes back once it
/// closes. A missing pipe yields a receiver that is already disconnected.
fn drain_pipe(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    if let Some(mut pipe) = pipe {
        thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = pipe.read_to_end(&mut buffer);
            let _ = sender.send(buffer);
        });
    }
    receiver
}

/// PIDs of every (transitive) child of `pid`.
#[cfg(target_os = "linux")]
fn descendant_pids(pid: u32) -> Vec<u32> {
    linux_proc::descendant_pids(pid)
}

/// Non-Linux Unix (macOS): walk children via `pgrep -P` since /proc is absent.
#[cfg(all(unix, not(target_os = "linux")))]
fn descendant_pids(pid: u32) -> Vec<u32> {
    let mut result = Vec::new();
    let mut queue = vec![pid];

    while let Some(parent) = queue.pop() {
        let Ok(output) = no_window_command("pgrep")
            .args(["-P", &parent.to_string()])
            .output()
        else {
            continue;
        };
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if let Ok(child) = line.trim().parse::<u32>()
                && !result.contains(&child)
            {
                result.push(child);
                queue.push(child);
            }
        }
    }

    result
}

/// /proc-based helpers: socket-inode lookup for port→PID resolution and a
/// ppid map for descendant walks. No external tools, works on every distro.
#[cfg(target_os = "linux")]
mod linux_proc {
    use std::collections::HashMap;
    use std::fs;
    use std::path::Path;

    /// Kernel socket inodes listening on local TCP `port` (IPv4 + IPv6).
    /// `/proc/net/tcp*` rows: `sl local_address rem_address st ... inode`,
    /// where `local_address` is `HEXADDR:HEXPORT` and st `0A` = LISTEN.
    pub(super) fn listening_socket_inodes(port: u16) -> Vec<u64> {
        let port_hex = format!("{port:04X}");
        let mut inodes = Vec::new();

        for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
            let Ok(content) = fs::read_to_string(table) else {
                continue;
            };
            for line in content.lines().skip(1) {
                let mut columns = line.split_whitespace();
                let (Some(_sl), Some(local), Some(_remote), Some(state)) = (
                    columns.next(),
                    columns.next(),
                    columns.next(),
                    columns.next(),
                ) else {
                    continue;
                };
                if state != "0A" || !local.ends_with(&format!(":{port_hex}")) {
                    continue;
                }
                // Remaining columns: tx_queue:rx_queue tr:tm->when retrnsmt uid
                // timeout inode — inode is the 6th of those.
                if let Some(inode) = columns.nth(5).and_then(|value| value.parse::<u64>().ok()) {
                    inodes.push(inode);
                }
            }
        }

        inodes
    }

    /// Scans `/proc/<pid>/fd` symlinks for `socket:[<inode>]` to find which
    /// process owns one of `inodes`. Only readable for same-user processes,
    /// which covers every server mserve manages.
    pub(super) fn pid_owning_socket_inode(inodes: &[u64]) -> Option<u32> {
        let targets: Vec<String> = inodes
            .iter()
            .map(|inode| format!("socket:[{inode}]"))
            .collect();

        for entry in fs::read_dir("/proc").ok()?.flatten() {
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|value| value.parse::<u32>().ok()) else {
                continue;
            };

            let fd_dir = Path::new("/proc").join(pid.to_string()).join("fd");
            let Ok(fds) = fs::read_dir(&fd_dir) else {
                continue;
            };
            for fd in fds.flatten() {
                if let Ok(link) = fs::read_link(fd.path())
                    && let Some(link) = link.to_str()
                    && targets.iter().any(|target| target == link)
                {
                    return Some(pid);
                }
            }
        }

        None
    }

    /// Transitive children of `pid` via one pass over `/proc/*/stat` ppids.
    pub(super) fn descendant_pids(pid: u32) -> Vec<u32> {
        let mut children_of: HashMap<u32, Vec<u32>> = HashMap::new();

        let Ok(entries) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(child) = name.to_str().and_then(|value| value.parse::<u32>().ok()) else {
                continue;
            };
            let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            // stat: `pid (comm) state ppid …` — comm may contain spaces and
            // parens, so parse from after the *last* ')'.
            let Some((_, after_comm)) = stat.rsplit_once(')') else {
                continue;
            };
            let Some(ppid) = after_comm
                .split_whitespace()
                .nth(1)
                .and_then(|value| value.parse::<u32>().ok())
            else {
                continue;
            };
            children_of.entry(ppid).or_default().push(child);
        }

        let mut result = Vec::new();
        let mut queue = vec![pid];
        while let Some(parent) = queue.pop() {
            if let Some(children) = children_of.get(&parent) {
                for &child in children {
                    if !result.contains(&child) {
                        result.push(child);
                        queue.push(child);
                    }
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::find_listening_pid_in_netstat;

    const NETSTAT_EN: &str = "
Active Connections

  Proto  Local Address          Foreign Address        State           PID
  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       1204
  TCP    127.0.0.1:25565        127.0.0.1:50122        ESTABLISHED     9000
  TCP    0.0.0.0:25565          0.0.0.0:0              LISTENING       4321
  TCP    [::]:25565             [::]:0                 LISTENING       4321
";

    // German Windows: the header and the state column are translated.
    const NETSTAT_DE: &str = "
Aktive Verbindungen

  Proto  Lokale Adresse         Remoteadresse          Status           PID
  TCP    127.0.0.1:25565        127.0.0.1:50122        HERGESTELLT      9000
  TCP    0.0.0.0:25565          0.0.0.0:0              ABHÖREN          4321
";

    #[test]
    fn finds_the_listener_not_an_established_connection() {
        assert_eq!(find_listening_pid_in_netstat(NETSTAT_EN, 25565), Some(4321));
    }

    #[test]
    fn ignores_the_localized_state_column() {
        assert_eq!(find_listening_pid_in_netstat(NETSTAT_DE, 25565), Some(4321));
    }

    #[test]
    fn ipv6_only_listener_and_missing_port() {
        let ipv6 = "  TCP    [::]:25566             [::]:0                 LISTENING       77\n";
        assert_eq!(find_listening_pid_in_netstat(ipv6, 25566), Some(77));
        assert_eq!(find_listening_pid_in_netstat(NETSTAT_EN, 25570), None);
        // Port 5565 must not match ":25565".
        assert_eq!(find_listening_pid_in_netstat(NETSTAT_EN, 5565), None);
    }
}
