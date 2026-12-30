//! Linux firewall provisioning — the counterpart of `windows_firewall.rs`.
//!
//! Opens a server port in whichever firewall manager the distro actually runs:
//! **firewalld** (Fedora/RHEL/openSUSE) or **ufw** (Ubuntu/Debian). When
//! neither is active the kernel isn't filtering inbound traffic, so there is
//! nothing to configure and the call succeeds with a note. Elevation goes
//! through `pkexec` (polkit) — the Linux analogue of the UAC flow on Windows.

use super::core::no_window_command;

fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

fn command_exists(name: &str) -> bool {
    no_window_command("sh")
        .args(["-c", &format!("command -v {name}")])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// `firewall-cmd --state` prints `running` (exit 0) without privileges when the
/// firewalld daemon is active.
fn firewalld_running() -> bool {
    no_window_command("firewall-cmd")
        .arg("--state")
        .output()
        .map(|output| {
            output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "running"
        })
        .unwrap_or(false)
}

/// ufw's enabled flag lives in the world-readable `/etc/ufw/ufw.conf`, so we
/// can check it without prompting for a password.
fn ufw_enabled() -> bool {
    if !command_exists("ufw") {
        return false;
    }
    std::fs::read_to_string("/etc/ufw/ufw.conf")
        .map(|content| {
            content.lines().any(|line| {
                let line = line.trim();
                !line.starts_with('#') && line.replace(' ', "") == "ENABLED=yes"
            })
        })
        .unwrap_or(false)
}

/// Runs `program args…` directly when root, otherwise via `pkexec` (which shows
/// the desktop's polkit password prompt). `manual` is what to type instead when
/// pkexec is missing.
fn run_privileged(program: &str, args: &[&str], manual: &str) -> Result<(), String> {
    let output = if is_root() {
        no_window_command(program).args(args).output()
    } else {
        if !command_exists("pkexec") {
            return Err(format!(
                "Administrator access is required but pkexec (polkit) is not installed. Run manually: {manual}"
            ));
        }
        no_window_command("pkexec").arg(program).args(args).output()
    }
    .map_err(|err| format!("Failed to run {program}: {err}"))?;

    if output.status.success() {
        return Ok(());
    }

    // pkexec: 126 = dialog dismissed, 127 = authorization failed.
    if let Some(code) = output.status.code()
        && (code == 126 || code == 127)
    {
        return Err(
            "Administrator access was canceled. Please approve the password prompt to add firewall rules."
                .to_string(),
        );
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let details = if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        format!("{program} failed with no output.")
    };
    Err(format!(
        "Failed creating firewall rule ({program}). {details}"
    ))
}

/// Adds the permanent rules, then reloads so they apply now. When only the
/// reload fails the rules stay saved. They carry no mserve name, so a port the
/// user had already opened can't be told apart and nothing is removed: the
/// script says they apply later instead (BUG-101). `port` is a u16 and the text
/// has no quote of its own, so there is nothing to inject.
fn firewalld_script(port: u16) -> String {
    format!(
        "firewall-cmd --permanent --add-port={port}/tcp --add-port={port}/udp && {{ firewall-cmd --reload || {{ echo 'The rule for port {port} was saved but is not loaded yet. It will apply at the next firewalld reload or restart. If you did not open this port before, you can remove it with: sudo firewall-cmd --permanent --remove-port={port}/tcp --remove-port={port}/udp' >&2; exit 1; }}; }}"
    )
}

/// Allows inbound TCP + UDP on `port` in the active firewall manager. Returns a
/// description of what was configured (mirrors the rule-name list the Windows
/// path returns).
pub(in crate::app) fn forward_port_linux_firewall(port: u16) -> Result<Vec<String>, String> {
    if firewalld_running() {
        // One privileged call (one password prompt) for both rules + the reload.
        run_privileged(
            "sh",
            &["-c", &firewalld_script(port)],
            &format!(
                "sudo firewall-cmd --permanent --add-port={port}/tcp --add-port={port}/udp && sudo firewall-cmd --reload"
            ),
        )?;
        return Ok(vec![
            format!("firewalld: {port}/tcp"),
            format!("firewalld: {port}/udp"),
        ]);
    }

    if ufw_enabled() {
        // A bare port allows both TCP and UDP in one rule.
        run_privileged(
            "ufw",
            &["allow", &port.to_string()],
            &format!("sudo ufw allow {port}"),
        )?;
        return Ok(vec![format!("ufw: allow {port} (TCP + UDP)")]);
    }

    Ok(vec![format!(
        "No active firewall (firewalld/ufw) detected. Port {port} is not being blocked locally, so no rules were needed."
    )])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the script with a shell function standing in for `firewall-cmd`
    /// (the real one is never run), failing on the call that has `failing`.
    fn run_script(failing: &str) -> (bool, String) {
        let script = firewalld_script(25565).replacen("firewall-cmd --", "stand_in --", 2);
        let stand_in = format!("stand_in() {{ echo \"ran $1\" >&2; [ \"$1\" != '{failing}' ]; }}");
        let output = no_window_command("sh")
            .args(["-c", &format!("{stand_in}\n{script}")])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.success(), stderr)
    }

    /// BUG-101
    #[test]
    fn a_failed_reload_says_the_saved_rule_applies_later() {
        let (success, stderr) = run_script("--reload");
        assert!(!success);
        assert!(stderr.contains("ran --reload"), "{stderr}");
        assert!(
            stderr.contains("It will apply at the next firewalld reload or restart."),
            "{stderr}"
        );
        assert!(
            stderr.contains("--remove-port=25565/tcp --remove-port=25565/udp"),
            "{stderr}"
        );
    }

    #[test]
    fn a_failed_add_neither_reloads_nor_claims_a_saved_rule() {
        let (success, stderr) = run_script("--permanent");
        assert!(!success);
        assert!(!stderr.contains("ran --reload"), "{stderr}");
        assert!(!stderr.contains("was saved"), "{stderr}");
    }

    #[test]
    fn a_working_reload_succeeds_without_the_note() {
        let (success, stderr) = run_script("");
        assert!(success, "{stderr}");
        assert!(!stderr.contains("was saved"), "{stderr}");
    }
}
