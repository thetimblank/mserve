use super::no_window_command;
use std::os::windows::process::CommandExt;

/// One rule of a firewall setup, with the command lines that remove and add it.
/// The admin and the elevated path both run these lines through `cmd`.
struct FirewallRule {
    name: String,
    delete: String,
    add: String,
}

/// Every rule a setup for `port` consists of.
fn firewall_rules(port: u16) -> Vec<FirewallRule> {
    let mut rules = Vec::with_capacity(4);
    for protocol in ["TCP", "UDP"] {
        for (direction, way) in [("in", "Inbound"), ("out", "Outbound")] {
            let name = format!("MC Server {port} {protocol} {way} Allow");
            rules.push(FirewallRule {
                delete: format!(
                    "netsh advfirewall firewall delete rule name=\"{name}\" protocol={protocol} localport={port}"
                ),
                add: format!(
                    "netsh advfirewall firewall add rule name=\"{name}\" dir={direction} action=allow protocol={protocol} localport={port}"
                ),
                name,
            });
        }
    }
    rules
}

/// Allows TCP + UDP on `port` in Windows Defender Firewall, asking for
/// administrator access when needed. Returns the names of the rules. All or
/// nothing: when a rule fails, every rule of the setup is removed again. That
/// includes rules from an earlier setup of the same port, which were already
/// deleted to make room for the new ones.
pub(in crate::app) fn forward_port_windows_firewall(port: u16) -> Result<Vec<String>, String> {
    let rules = firewall_rules(port);
    if is_windows_admin()? {
        add_firewall_rules(&rules)?;
    } else {
        add_firewall_rules_elevated(&rules)?;
    }
    Ok(rules.into_iter().map(|rule| rule.name).collect())
}

fn add_firewall_rules(rules: &[FirewallRule]) -> Result<(), String> {
    // Best effort: netsh also fails when there is no rule to delete.
    let delete_all = || {
        for rule in rules {
            let _ = run_command_line(&rule.delete);
        }
    };

    delete_all();
    for rule in rules {
        if let Err(details) = run_command_line(&rule.add) {
            delete_all();
            return Err(format!(
                "Failed creating firewall rule '{}'. Ensure mserve is running as administrator. {details}",
                rule.name
            ));
        }
    }
    Ok(())
}

fn run_command_line(line: &str) -> Result<(), String> {
    let output = no_window_command("cmd.exe")
        .args(["/d", "/c"])
        .raw_arg(line)
        // cmd would otherwise look for netsh in the current directory first.
        .env("NoDefaultCurrentDirectoryInExePath", "1")
        .output()
        .map_err(|err| format!("Failed to run netsh: {err}"))?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Err(if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        "Unknown netsh error".to_string()
    })
}

fn is_windows_admin() -> Result<bool, String> {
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

fn add_firewall_rules_elevated(rules: &[FirewallRule]) -> Result<(), String> {
    let script = elevated_firewall_script(&elevated_firewall_cmd_chain(rules));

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

    Ok(())
}

/// `add_firewall_rules` as one `cmd /c` line for the elevated run, cleanup
/// included, so there is a single UAC prompt. The first failed add skips the
/// other adds, deletes every rule and exits non-zero, whatever the deletes
/// return. `&&` binds tighter than `||`, and both bind tighter than `&`.
fn elevated_firewall_cmd_chain(rules: &[FirewallRule]) -> String {
    let deletes: Vec<_> = rules.iter().map(|rule| rule.delete.as_str()).collect();
    let adds: Vec<_> = rules.iter().map(|rule| rule.add.as_str()).collect();
    let (deletes, adds) = (deletes.join(" & "), adds.join(" && "));
    format!("{deletes} & {adds} || ({deletes} & exit 1)")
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
    use std::path::Path;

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

    fn rule(delete: String, add: String) -> FirewallRule {
        FirewallRule {
            name: "Test rule".to_string(),
            delete,
            add,
        }
    }

    fn step(delete_code: u8, add_code: u8) -> FirewallRule {
        rule(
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
    fn quoted_step(delete_code: u8, add_code: u8) -> FirewallRule {
        rule(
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

    /// Four stand-in rules, each a folder in `store`, so a test can see which
    /// ones are left. Like netsh, deleting a missing one fails. `failing` is the
    /// index of an add that prints an error and creates nothing.
    fn stored_rules(store: &Path, failing: Option<usize>) -> Vec<FirewallRule> {
        (0..4)
            .map(|index| {
                let path = store.join(format!("rule {index}"));
                let path = path.display();
                let add = if failing == Some(index) {
                    "cmd /d /c \"echo Blocked by policy& exit 5\"".to_string()
                } else {
                    format!("cmd /d /c mkdir \"{path}\"")
                };
                rule(format!("cmd /d /c rmdir \"{path}\""), add)
            })
            .collect()
    }

    fn stored_count(store: &Path) -> usize {
        std::fs::read_dir(store).expect("store").count()
    }

    #[test]
    fn elevated_script_removes_every_rule_when_an_add_fails() {
        let store = tempfile::tempdir().expect("temp dir");
        // Left by an earlier, successful setup.
        std::fs::create_dir(store.path().join("rule 3")).expect("old rule");
        let chain = elevated_firewall_cmd_chain(&stored_rules(store.path(), Some(2)));
        assert_ne!(run_script_unelevated(&chain), 0, "chain: {chain}");
        assert_eq!(stored_count(store.path()), 0, "chain: {chain}");
    }

    #[test]
    fn elevated_script_keeps_every_rule_when_all_adds_succeed() {
        let store = tempfile::tempdir().expect("temp dir");
        let chain = elevated_firewall_cmd_chain(&stored_rules(store.path(), None));
        assert_eq!(run_script_unelevated(&chain), 0, "chain: {chain}");
        assert_eq!(stored_count(store.path()), 4, "chain: {chain}");
    }

    #[test]
    fn elevated_chain_still_fails_when_the_cleanup_fails_or_succeeds() {
        for delete_code in [0, 1] {
            let chain = elevated_firewall_cmd_chain(&[step(delete_code, 0), step(delete_code, 5)]);
            assert_ne!(run_chain(&chain), 0, "chain: {chain}");
        }
    }

    /// ShellExecute (behind `-Verb RunAs`) is documented to cap its command line
    /// at about 2048 characters, well below cmd's own 8191.
    #[test]
    fn elevated_chain_for_the_longest_port_fits_the_command_line_limit() {
        let chain = elevated_firewall_cmd_chain(&firewall_rules(u16::MAX));
        assert!(chain.len() < 2000, "{} characters: {chain}", chain.len());
    }

    #[test]
    fn admin_path_removes_every_rule_and_returns_the_original_error_when_an_add_fails() {
        let store = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(store.path().join("rule 3")).expect("old rule");
        let error = add_firewall_rules(&stored_rules(store.path(), Some(2)))
            .expect_err("the third add fails");
        assert!(error.contains("Blocked by policy"), "{error}");
        assert_eq!(stored_count(store.path()), 0);
    }

    #[test]
    fn admin_path_returns_the_original_error_when_the_cleanup_fails() {
        let failing_add = "cmd /d /c \"echo Blocked by policy& exit 5\"".to_string();
        let error = add_firewall_rules(&[
            step(1, 0),
            rule("cmd /d /c exit 1".to_string(), failing_add),
        ])
        .expect_err("the second add fails");
        assert!(error.contains("Blocked by policy"), "{error}");
    }

    #[test]
    fn admin_path_keeps_every_rule_when_all_adds_succeed() {
        let store = tempfile::tempdir().expect("temp dir");
        add_firewall_rules(&stored_rules(store.path(), None)).expect("all adds succeed");
        assert_eq!(stored_count(store.path()), 4);
    }

    #[test]
    fn admin_path_never_runs_a_program_from_the_current_directory() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("planted.bat"), "@exit /b 0").expect("planted file");
        let line = format!("cd /d \"{}\" && planted", dir.path().display());
        run_command_line(&line).expect_err("the planted file is not found");
    }
}
