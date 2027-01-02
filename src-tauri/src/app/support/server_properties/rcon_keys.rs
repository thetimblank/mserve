//! The RCON keys mserve provisions and protects.

use super::entries::{escape_property_value, property_value};
use super::{apply_properties, apply_updates, properties_path, read_untrimmed_property};
use crate::app::RconConfig;
use crate::app::support::core::get_runtime_config;
use rand::Rng;
use std::net::TcpListener;
use std::path::Path;

/// Reads an already-provisioned RCON config from `server.properties` without
/// modifying anything. Used to adopt servers we did not start.
pub(in crate::app) fn read_rcon_config(directory: &Path) -> Option<RconConfig> {
    let enabled = read_untrimmed_property(directory, "enable-rcon")
        .is_some_and(|value| value.eq_ignore_ascii_case("true"));
    if !enabled {
        return None;
    }
    let port = read_untrimmed_property(directory, "rcon.port")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0)?;
    let password =
        read_untrimmed_property(directory, "rcon.password").filter(|value| !value.is_empty())?;
    Some(RconConfig { port, password })
}

/// The keys `ensure_rcon_enabled` sets on every start, with the value it
/// writes. While mserve manages RCON, any other value would be undone silently
/// on the next start, so the save commands don't write it.
pub(in crate::app) const MSERVE_MANAGED_PROPERTIES: [(&str, &str); 2] =
    [("enable-rcon", "true"), ("broadcast-rcon-to-ops", "false")];

const MANAGED_RCON_REASON: &str = "mserve manages RCON and sets it every time the server starts. To change it, turn off \"Let mserve use RCON\" in this server's RCON settings first.";

/// Whether mserve manages RCON for the server in `directory`: on unless its
/// mserve.json says `rcon_enabled: false`. A missing or unreadable mserve.json
/// counts as on, the default.
pub(in crate::app) fn is_rcon_managed(directory: &Path) -> bool {
    get_runtime_config(directory)
        .ok()
        .is_none_or(|config| config.rcon_enabled())
}

/// Turns RCON off in `server.properties` when the user stops mserve managing
/// it. RCON is off by default, so a server without the file is left alone. The
/// port and password stay, so turning it back on reuses them.
pub(in crate::app) fn disable_rcon(directory: &Path) -> Result<(), String> {
    if !properties_path(directory).is_file() {
        return Ok(());
    }
    apply_properties(directory, &[("enable-rcon", "false".to_string())])
}

/// Refuses setting a key mserve manages to a value it would undo on the next start.
pub(in crate::app) fn check_managed_property(key: &str, value: &str) -> Result<(), String> {
    match MSERVE_MANAGED_PROPERTIES
        .iter()
        .find(|(managed, _)| managed.eq_ignore_ascii_case(key.trim()))
    {
        Some((managed, forced)) if !value.trim().eq_ignore_ascii_case(forced) => Err(format!(
            "{managed} can't be set to \"{}\" here. {MANAGED_RCON_REASON}",
            value.trim()
        )),
        _ => Ok(()),
    }
}

/// Prepares a whole-file `server.properties` save: a key mserve manages that
/// `next` would change to anything but the value mserve sets keeps its value
/// from `current` (or mserve's, when the file has none). Returns the text to
/// save and, when a key was kept, a warning saying so. A file mserve hasn't
/// provisioned yet saves as it is when those keys are left alone.
pub(in crate::app) fn keep_managed_properties(
    current: &str,
    next: String,
) -> (String, Option<String>) {
    let mut kept: Vec<(&str, String)> = Vec::new();
    for (key, forced) in MSERVE_MANAGED_PROPERTIES {
        let current_value = property_value(current, key);
        let next_value = property_value(&next, key);
        if next_value == current_value
            || next_value.is_some_and(|value| value.eq_ignore_ascii_case(forced))
        {
            continue;
        }
        let value = current_value
            .filter(|value| !value.is_empty())
            .map_or_else(|| forced.to_string(), |value| escape_property_value(&value));
        kept.push((key, value));
    }
    if kept.is_empty() {
        return (next, None);
    }

    let text = String::from_utf8_lossy(&apply_updates(next.as_bytes(), &kept)).into_owned();
    let kept_list = kept
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(" and ");
    let warning =
        format!("server.properties was saved, but mserve kept {kept_list}. {MANAGED_RCON_REASON}");
    (text, Some(warning))
}

/// Prepares a whole-file `server.properties` save: the RCON port and password
/// keep their value from `current` when `next` lacks them or still has the ones
/// in `loaded`, the text the editor read. A start may have set them since. Any
/// other value is the user's own edit and is saved.
pub(in crate::app) fn keep_rcon_credentials(
    current: &str,
    loaded: Option<&str>,
    next: String,
) -> String {
    let mut kept: Vec<(&str, String)> = Vec::new();
    for key in ["rcon.port", "rcon.password"] {
        let Some(current_value) = property_value(current, key) else {
            continue;
        };
        let next_value = property_value(&next, key);
        let edited = next_value.is_some()
            && loaded.is_none_or(|loaded| property_value(loaded, key) != next_value);
        if !edited && next_value.as_ref() != Some(&current_value) {
            kept.push((key, escape_property_value(&current_value)));
        }
    }
    if kept.is_empty() {
        return next;
    }
    String::from_utf8_lossy(&apply_updates(next.as_bytes(), &kept)).into_owned()
}

/// Ensures RCON is enabled with a port + password, reusing any existing valid
/// values and only writing when something is missing/incorrect. Returns the
/// effective config. The file is created if it does not exist yet (the server
/// fills in the remaining defaults on first launch).
pub(in crate::app) fn ensure_rcon_enabled(directory: &Path) -> Result<RconConfig, String> {
    let existing_port = read_untrimmed_property(directory, "rcon.port")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0);
    let existing_password =
        read_untrimmed_property(directory, "rcon.password").filter(|value| !value.is_empty());
    let enabled = read_untrimmed_property(directory, "enable-rcon")
        .is_some_and(|value| value.eq_ignore_ascii_case("true"));
    let broadcast_silenced = read_untrimmed_property(directory, "broadcast-rcon-to-ops")
        .is_some_and(|value| value.eq_ignore_ascii_case("false"));

    let port = existing_port.unwrap_or_else(free_loopback_port);
    let password = existing_password.clone().unwrap_or_else(generate_password);

    let needs_write =
        !enabled || existing_port.is_none() || existing_password.is_none() || !broadcast_silenced;

    if needs_write {
        let updates = [
            ("enable-rcon", "true".to_string()),
            ("rcon.port", port.to_string()),
            ("rcon.password", escape_property_value(&password)),
            ("broadcast-rcon-to-ops", "false".to_string()),
        ];
        apply_properties(directory, &updates)?;
    }

    Ok(RconConfig { port, password })
}

/// Gives a copied server its own RCON port and password: with the original's,
/// mserve could reach the original while both run. A file without them is left
/// for the next start to fill in.
pub(in crate::app) fn renew_rcon_credentials(directory: &Path) -> Result<(), String> {
    if read_untrimmed_property(directory, "rcon.port").is_none()
        && read_untrimmed_property(directory, "rcon.password").is_none()
    {
        return Ok(());
    }
    apply_properties(
        directory,
        &[
            ("rcon.port", free_loopback_port().to_string()),
            ("rcon.password", generate_password()),
        ],
    )
}

/// Asks the OS for a free loopback TCP port by binding to port 0 and reading the
/// assignment back. There is a tiny race before the server claims it, which is
/// acceptable here.
fn free_loopback_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .ok()
        .and_then(|listener| listener.local_addr().ok())
        .map_or(25575, |address| address.port())
}

fn generate_password() -> String {
    rand::thread_rng()
        .sample_iter(&rand::distributions::Alphanumeric)
        .take(24)
        .map(char::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::test_support::write_latin1_properties;
    use super::super::{properties_path, read_property};
    use super::*;

    use std::fs;

    #[test]
    fn ensure_rcon_enabled_writes_every_managed_property_value() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            properties_path(dir.path()),
            "enable-rcon=false\nbroadcast-rcon-to-ops=true\n",
        )
        .unwrap();
        ensure_rcon_enabled(dir.path()).unwrap();
        for (key, forced) in MSERVE_MANAGED_PROPERTIES {
            assert_eq!(read_property(dir.path(), key).as_deref(), Some(forced));
            assert!(check_managed_property(key, forced).is_ok());
        }
    }

    #[test]
    fn ensure_rcon_enabled_keeps_every_byte_of_a_latin1_file() {
        let dir = tempfile::tempdir().unwrap();
        let (path, latin1) = write_latin1_properties(dir.path());
        let config = ensure_rcon_enabled(dir.path()).unwrap();

        let written = fs::read(&path).unwrap();
        assert!(
            written.starts_with(&latin1),
            "original lines must be untouched"
        );
        let added = String::from_utf8(written[latin1.len()..].to_vec()).unwrap();
        assert_eq!(
            added,
            format!(
                "enable-rcon=true\nrcon.port={}\nrcon.password={}\nbroadcast-rcon-to-ops=false\n",
                config.port, config.password
            )
        );

        // The provisioned config is read back, so the next start reuses it
        // without writing again.
        let again = ensure_rcon_enabled(dir.path()).unwrap();
        assert_eq!((again.port, again.password), (config.port, config.password));
        assert_eq!(fs::read(&path).unwrap(), written);
    }

    #[test]
    fn a_later_enable_rcon_false_is_fixed_on_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = properties_path(dir.path());
        fs::write(
            &path,
            "enable-rcon=true\nrcon.port=40000\nrcon.password=old\nbroadcast-rcon-to-ops=false\n\
             enable-rcon=false\nrcon.port=40005\nrcon.password=new\n",
        )
        .unwrap();
        assert!(read_rcon_config(dir.path()).is_none());

        let config = ensure_rcon_enabled(dir.path()).unwrap();
        assert_eq!((config.port, config.password.as_str()), (40005, "new"));
        assert_eq!(
            read_property(dir.path(), "enable-rcon").as_deref(),
            Some("true")
        );
        assert!(
            !fs::read_to_string(&path)
                .unwrap()
                .contains("enable-rcon=false")
        );
    }

    #[test]
    fn rcon_values_the_server_rejects_for_a_trailing_space_are_rewritten() {
        // Minecraft doesn't trim: `true ` is not true and `25580 ` is no number.
        let dir = tempfile::tempdir().unwrap();
        let path = properties_path(dir.path());
        fs::write(
            &path,
            "enable-rcon=true \nrcon.port=25580 \nrcon.password=pw \nbroadcast-rcon-to-ops=false\n",
        )
        .unwrap();
        assert!(read_rcon_config(dir.path()).is_none());
        let config = ensure_rcon_enabled(dir.path()).unwrap();
        // The space is part of the password the server checks.
        assert_eq!(config.password, "pw ");
        let written = fs::read_to_string(&path).unwrap();
        assert!(written.starts_with(&format!(
            "enable-rcon=true\nrcon.port={}\nrcon.password=pw \n",
            config.port
        )));
    }

    #[test]
    fn an_rcon_password_with_escapes_is_the_one_the_server_uses() {
        // Minecraft rewrites the file on start and escapes `!`, `:`, `=` and `\`.
        let dir = tempfile::tempdir().unwrap();
        let path = properties_path(dir.path());
        fs::write(
            &path,
            "enable-rcon=false\nrcon.port=25580\nrcon.password=a\\!b\\\\c\n",
        )
        .unwrap();
        assert_eq!(ensure_rcon_enabled(dir.path()).unwrap().password, r"a!b\c");
        assert_eq!(read_rcon_config(dir.path()).unwrap().password, r"a!b\c");
    }

    #[test]
    fn ensure_rcon_enabled_creates_the_file_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let config = ensure_rcon_enabled(dir.path()).unwrap();
        let stored = read_rcon_config(dir.path()).unwrap();
        assert_eq!(
            (stored.port, stored.password),
            (config.port, config.password)
        );
    }
}
