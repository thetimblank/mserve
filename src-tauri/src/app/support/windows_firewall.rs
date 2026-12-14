use super::no_window_command;

pub(in crate::app) fn add_windows_firewall_rule(
    port: u16,
    protocol: &str,
    direction: &str,
) -> Result<String, String> {
    let rule_name = firewall_rule_name(port, protocol, direction);

    let _ = no_window_command("netsh")
        .args([
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            &format!("name={rule_name}"),
            &format!("protocol={protocol}"),
            &format!("localport={port}"),
        ])
        .output();

    let output = no_window_command("netsh")
        .args([
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &format!("name={rule_name}"),
            &format!("dir={direction}"),
            "action=allow",
            &format!("protocol={protocol}"),
            &format!("localport={port}"),
        ])
        .output()
        .map_err(|err| format!("Failed to run netsh: {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let details = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            "Unknown netsh error".to_string()
        };

        return Err(format!(
            "Failed creating firewall rule '{rule_name}'. Ensure mserve is running as administrator. {details}"
        ));
    }

    Ok(rule_name)
}

pub(in crate::app) fn firewall_rule_name(port: u16, protocol: &str, direction: &str) -> String {
    let way = if direction.eq_ignore_ascii_case("in") {
        "Inbound"
    } else {
        "Outbound"
    };
    format!("MC Server {port} {protocol} {way} Allow")
}

pub(in crate::app) fn is_windows_admin() -> Result<bool, String> {
    let output = no_window_command("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)",
        ])
        .output()
        .map_err(|err| format!("Failed checking admin status: {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Failed checking admin status.".to_string()
        } else {
            format!("Failed checking admin status: {stderr}")
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout)
        .trim()
        .to_ascii_lowercase();
    Ok(stdout == "true")
}

pub(in crate::app) fn forward_port_windows_firewall_elevated(
    port: u16,
) -> Result<Vec<String>, String> {
    let mut rule_names = Vec::with_capacity(4);
    let mut steps: Vec<(String, String)> = Vec::with_capacity(4);

    for protocol in ["TCP", "UDP"] {
        for direction in ["in", "out"] {
            let rule_name = firewall_rule_name(port, protocol, direction);
            rule_names.push(rule_name.clone());
            steps.push((
                format!(
                    "netsh advfirewall firewall delete rule name=\"{rule_name}\" protocol={protocol} localport={port}"
                ),
                format!(
                    "netsh advfirewall firewall add rule name=\"{rule_name}\" dir={direction} action=allow protocol={protocol} localport={port}"
                ),
            ));
        }
    }

    let script = elevated_firewall_script(&elevated_firewall_cmd_chain(&steps));

    let output = no_window_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .map_err(|err| format!("Failed requesting administrator access: {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let details = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            // The elevated cmd's own output can't be captured, so an empty
            // result means the UAC prompt was approved and a netsh add failed.
            "Windows Firewall did not accept one of the rules.".to_string()
        };

        let lower = details.to_ascii_lowercase();
        if lower.contains("operation was canceled")
            || lower.contains("operation was cancelled")
            || lower.contains("canceled by the user")
            || lower.contains("cancelled by the user")
        {
            return Err("Administrator access was canceled. Please approve the UAC prompt to add firewall rules.".to_string());
        }

        return Err(format!(
            "Failed to add firewall rules with administrator access. {details}"
        ));
    }

    Ok(rule_names)
}

/// Joins `(delete, add)` netsh steps into one `cmd /c` line for the elevated
/// run. A failed delete is ignored (netsh fails when there is no rule yet), but
/// a failed add exits at once with a non-zero code, so `cmd`'s exit code no
/// longer reflects only the last command. `&&`/`||` bind tighter than `&`.
fn elevated_firewall_cmd_chain(steps: &[(String, String)]) -> String {
    steps
        .iter()
        .map(|(delete, add)| format!("{delete} & {add} || exit 1"))
        .collect::<Vec<_>>()
        .join(" & ")
}

/// PowerShell script that runs `cmd_chain` in an elevated `cmd.exe` (UAC
/// prompt) and exits with that cmd's exit code.
fn elevated_firewall_script(cmd_chain: &str) -> String {
    let escaped_cmd_chain = cmd_chain.replace('\'', "''");
    format!(
        "$ErrorActionPreference = 'Stop'; $cmd = '{escaped_cmd_chain}'; $proc = Start-Process -FilePath cmd.exe -Verb RunAs -ArgumentList @('/d','/c',$cmd) -Wait -PassThru; exit $proc.ExitCode"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;

    /// Runs a chain the way the elevated path does (`cmd.exe /d /c <chain>`,
    /// unquoted like Start-Process joins its argument list) and returns the exit code.
    fn run_chain(chain: &str) -> i32 {
        std::process::Command::new("cmd.exe")
            .args(["/d", "/c"])
            .raw_arg(chain)
            .output()
            .expect("cmd.exe runs")
            .status
            .code()
            .expect("exit code")
    }

    fn step(delete_code: u8, add_code: u8) -> (String, String) {
        (
            format!("cmd /d /c exit {delete_code}"),
            format!("cmd /d /c exit {add_code}"),
        )
    }

    #[test]
    fn elevated_chain_fails_when_an_earlier_add_fails() {
        let chain = elevated_firewall_cmd_chain(&[step(0, 0), step(0, 5), step(0, 0), step(0, 0)]);
        assert_ne!(run_chain(&chain), 0, "chain: {chain}");
    }

    #[test]
    fn elevated_chain_fails_when_the_first_add_fails() {
        let chain = elevated_firewall_cmd_chain(&[step(0, 1), step(0, 0), step(0, 0), step(0, 0)]);
        assert_ne!(run_chain(&chain), 0, "chain: {chain}");
    }

    #[test]
    fn elevated_chain_succeeds_when_every_add_succeeds_even_if_deletes_fail() {
        // netsh exits non-zero when there is no rule to delete (first-time setup).
        let chain = elevated_firewall_cmd_chain(&[step(1, 0), step(1, 0), step(1, 0), step(1, 0)]);
        assert_eq!(run_chain(&chain), 0, "chain: {chain}");
    }

    /// Runs the production PowerShell script without `-Verb RunAs` (no UAC
    /// prompt), so its quoting and Start-Process argument joining are covered.
    fn run_script_unelevated(chain: &str) -> i32 {
        let script = elevated_firewall_script(chain);
        assert!(script.contains(" -Verb RunAs "));
        let script = script.replace(" -Verb RunAs ", " -WindowStyle Hidden ");
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
            .expect("powershell runs")
            .status
            .code()
            .expect("exit code")
    }

    /// Like `step`, with quoted arguments as the real `name="..."` netsh calls have.
    fn quoted_step(delete_code: u8, add_code: u8) -> (String, String) {
        (
            format!("cmd /d /c \"exit {delete_code}\""),
            format!("cmd /d /c \"exit {add_code}\""),
        )
    }

    #[test]
    fn elevated_script_fails_when_an_earlier_add_fails() {
        let chain = elevated_firewall_cmd_chain(&[quoted_step(1, 5), quoted_step(1, 0)]);
        assert_ne!(run_script_unelevated(&chain), 0, "chain: {chain}");
    }

    #[test]
    fn elevated_script_succeeds_when_every_add_succeeds() {
        let chain = elevated_firewall_cmd_chain(&[quoted_step(1, 0), quoted_step(1, 0)]);
        assert_eq!(run_script_unelevated(&chain), 0, "chain: {chain}");
    }
}
