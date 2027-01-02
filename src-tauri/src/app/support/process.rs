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

mod bounded_output;
mod lifetime;

#[cfg(any(windows, all(unix, not(target_os = "linux"))))]
use super::core::no_window_command;

pub(in crate::app) use bounded_output::*;
pub(in crate::app) use lifetime::*;

/// The PIDs of every process listening on local TCP `port`, on any address.
/// Empty as well when the listener can't be looked up (on Unix, another user's).
pub(in crate::app) fn pids_listening_on_port(port: u16) -> Vec<u32> {
    #[cfg(windows)]
    {
        // Without `-p TCP`, which leaves out sockets that only listen on IPv6.
        no_window_command("netstat")
            .arg("-ano")
            .output()
            .map(|output| {
                listening_pids_in_netstat(&String::from_utf8_lossy(&output.stdout), port).collect()
            })
            .unwrap_or_default()
    }

    #[cfg(target_os = "linux")]
    {
        let inodes = linux_proc::listening_socket_inodes(port);
        if inodes.is_empty() {
            return Vec::new();
        }
        linux_proc::pids_owning_socket_inodes(&inodes).collect()
    }

    #[cfg(target_os = "macos")]
    {
        no_window_command("lsof")
            .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-t"])
            .output()
            .map(|output| {
                String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .filter_map(|line| line.trim().parse::<u32>().ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = port;
        Vec::new()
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
        listening_pids_in_netstat(&String::from_utf8_lossy(&output.stdout), port).next()
    }

    #[cfg(target_os = "linux")]
    {
        let inodes = linux_proc::listening_socket_inodes(port);
        if inodes.is_empty() {
            return None;
        }
        linux_proc::pids_owning_socket_inodes(&inodes).next()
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

/// Parses `netstat -ano` output for the PIDs listening on `port`.
///
/// The state column ("LISTENING") is localized (e.g. German "ABHÖREN"), so a
/// listener is recognized by its unspecified foreign address instead, which
/// netstat never translates: `0.0.0.0:0` (IPv4) or `[::]:0` (IPv6).
#[cfg_attr(not(windows), allow(dead_code))]
fn listening_pids_in_netstat(stdout: &str, port: u16) -> impl Iterator<Item = u32> {
    let suffix = format!(":{port}");

    stdout.lines().filter_map(move |line| {
        // "  TCP  0.0.0.0:25565  0.0.0.0:0  LISTENING  12345"
        let columns: Vec<&str> = line.split_whitespace().collect();
        let [proto, local, foreign, _state, pid] = columns.as_slice() else {
            return None;
        };
        if !proto.eq_ignore_ascii_case("TCP")
            || !matches!(*foreign, "0.0.0.0:0" | "[::]:0")
            || !local.ends_with(&suffix)
        {
            return None;
        }
        pid.parse::<u32>().ok().filter(|pid| *pid > 4)
    })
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
        // Collect descendants before killing anything — a dead parent reparents
        // its children to init and they'd escape the walk.
        let descendants = descendant_pids(pid);

        // SIGKILL cannot be blocked; a target that still shows up afterwards is
        // an unreaped zombie, which no longer holds the port. So delivery is
        // success, and so is a target that is already gone (ESRCH).
        signal_tree(pid, &descendants, |target| {
            // SAFETY: kill(2) takes no pointers.
            let sent = unsafe { libc::kill(target, libc::SIGKILL) } == 0;
            !sent && std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
        })
    }

    #[cfg(not(any(windows, unix)))]
    {
        let _ = pid;
        Err("Killing a process tree is not supported on this platform.".to_string())
    }
}

/// Signals `pid`'s tree through `refused`, which sends one SIGKILL (a negative
/// target is a process group) and says whether the system refused it. A refusal
/// doesn't keep the other signals from going out. A tree with PID 0 or 1 in it is
/// not signaled at all.
#[cfg_attr(not(unix), allow(dead_code))]
fn signal_tree(
    pid: u32,
    descendants: &[u32],
    mut refused: impl FnMut(i32) -> bool,
) -> Result<(), String> {
    // To kill(2), -1 is every process and 0 is mserve's own group. PID 1 is the
    // system's init, or whatever a container was started with.
    if let Some(reserved) = [pid].iter().chain(descendants).find(|&&pid| pid <= 1) {
        return Err(format!(
            "PID {reserved} is the main process of this system or container, so mserve won't kill it. Stop it where it was started."
        ));
    }
    let target = i32::try_from(pid).map_err(|_| format!("PID {pid} is out of range."))?;
    let mut denied: Vec<i32> = Vec::new();

    // The group first (covers everything we spawned; pgid == pid), then each
    // process individually for adopted trees that aren't their own group leader.
    if refused(-target) {
        denied.push(target);
    }
    let descendants = descendants
        .iter()
        .filter_map(|&pid| i32::try_from(pid).ok());
    for process in descendants.chain([target]) {
        if refused(process) && !denied.contains(&process) {
            denied.push(process);
        }
    }

    if denied.is_empty() {
        return Ok(());
    }
    let denied: Vec<String> = denied.iter().map(ToString::to_string).collect();
    Err(format!(
        "Not allowed to kill PID {}, which may belong to another user. Any other process in its tree was killed.",
        denied.join(", ")
    ))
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
    /// processes own one of `inodes`. Only readable for same-user processes,
    /// which covers every server mserve manages.
    pub(super) fn pids_owning_socket_inodes(inodes: &[u64]) -> impl Iterator<Item = u32> {
        let targets: Vec<String> = inodes
            .iter()
            .map(|inode| format!("socket:[{inode}]"))
            .collect();

        let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
        entries.filter_map(move |entry| {
            let name = entry.file_name();
            let pid = name.to_str()?.parse::<u32>().ok()?;

            let fd_dir = Path::new("/proc").join(pid.to_string()).join("fd");
            let owns_one = fs::read_dir(&fd_dir).ok()?.flatten().any(|fd| {
                fs::read_link(fd.path()).is_ok_and(|link| {
                    link.to_str()
                        .is_some_and(|link| targets.iter().any(|target| target == link))
                })
            });
            owns_one.then_some(pid)
        })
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
    use super::{listening_pids_in_netstat, pids_listening_on_port, signal_tree};

    fn find_listening_pid_in_netstat(stdout: &str, port: u16) -> Option<u32> {
        listening_pids_in_netstat(stdout, port).next()
    }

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

    #[test]
    fn a_refused_signal_is_an_error_and_the_rest_are_still_sent() {
        // BUG-135. The signals are faked: a real refusal needs another user's
        // process, and root is never refused.
        let mut sent = Vec::new();
        let err = signal_tree(40, &[41, 42], |target| {
            sent.push(target);
            target == 41
        })
        .unwrap_err();
        assert_eq!(sent, [-40, 41, 42, 40]);
        assert!(err.contains("PID 41,"), "{err}");

        // The group and then the process itself: named once.
        let err = signal_tree(40, &[], |_| true).unwrap_err();
        assert!(err.contains("PID 40,"), "{err}");

        assert_eq!(signal_tree(40, &[41], |_| false), Ok(()));
    }

    #[test]
    fn pid_0_and_1_are_refused_before_any_signal() {
        // BUG-144. Faked signals only: as a group these are mserve's own (0)
        // and every process there is (-1).
        for (pid, descendants) in [(1, &[41][..]), (0, &[1, 41]), (40, &[41, 0]), (40, &[1])] {
            let mut sent = Vec::new();
            let result = signal_tree(pid, descendants, |target| {
                sent.push(target);
                false
            });
            assert!(sent.is_empty(), "PID {pid}: signaled {sent:?}, {result:?}");
            assert!(result.unwrap_err().contains("won't kill"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn killing_a_tree_succeeds_also_once_it_is_gone() {
        // BUG-135: a process that is already gone is not a refused kill.
        use super::{isolate_in_own_process_group, kill_process_tree};

        let mut command = std::process::Command::new("sleep");
        command.arg("60");
        isolate_in_own_process_group(&mut command);
        let mut child = command.spawn().expect("spawn a long-lived process");
        let pid = child.id();

        assert_eq!(kill_process_tree(pid), Ok(()));
        assert!(!child.wait().unwrap().success());
        assert_eq!(kill_process_tree(pid), Ok(()));
    }

    #[test]
    fn every_listener_on_a_port_is_found() {
        let netstat = "
  TCP    192.168.1.10:25565     0.0.0.0:0              LISTENING       4321
  TCP    127.0.0.1:25565        0.0.0.0:0              LISTENING       77
";
        let pids: Vec<u32> = listening_pids_in_netstat(netstat, 25565).collect();
        assert_eq!(pids, [4321, 77]);

        // The real lookup, on a listener of this test's own.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(pids_listening_on_port(port).contains(&std::process::id()));
    }
}
