//! The server-file side of seamless wake: while the relay holds the public port,
//! the server listens on an internal loopback port and takes each player's real
//! address from a PROXY protocol header. So a relayed start writes
//! `server-port` = internal port and `server-ip=127.0.0.1` into
//! server.properties, and `proxy-protocol: true` into Paper's global config
//! (`proxies.proxy-protocol` in config/paper-global.yml, or
//! `settings.proxy-protocol` in an older Paper's paper.yml).
//!
//! The user's own values are recorded in the `.mserve-wake-relay.json` sidecar
//! before anything is rewritten, and put back when the run ends (into sleep
//! too). A sidecar still there later means mserve didn't get to: the next start,
//! and the first look at the server after mserve starts, restore from it. A key
//! is only put back while it still holds what mserve wrote, so a value changed
//! on purpose since is left alone.

use super::super::core::replace_file;
use super::super::file_errors::{file_read_error, file_write_error};
use super::super::server_properties::{
    apply_properties, decode_properties, escape_property_value, property_value, read_raw_property,
    with_properties,
};
use super::yaml_keys::{get_scalar, set_scalar};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const SIDECAR_FILE: &str = ".mserve-wake-relay.json";
const PROPERTIES_FILE: &str = "server.properties";
const PAPER_GLOBAL_FILE: &str = "config/paper-global.yml";
const LEGACY_PAPER_FILE: &str = "paper.yml";
const SPIGOT_FILE: &str = "spigot.yml";
/// Where a relayed server listens.
pub(in crate::app) const BACKEND_HOST: &str = "127.0.0.1";

/// Serializes rewrites and restores of one sidecar (a start, a run end and the
/// first runtime query can meet).
static SIDECAR_LOCK: Mutex<()> = Mutex::new(());

/// What mserve wrote for one value, and what was there before (`None`: the key
/// was missing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Rewrite {
    original: Option<String>,
    written: String,
}

/// The Paper config key mserve turned on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct YamlRewrite {
    /// Relative to the server directory, `/`-separated.
    file: String,
    path: Vec<String>,
    original: Option<String>,
    written: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct RelaySidecar {
    public_port: u16,
    internal_port: u16,
    server_port: Rewrite,
    server_ip: Rewrite,
    proxy_protocol: YamlRewrite,
}

/// Which file and key hold this server's `proxy-protocol` switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) struct ProxyProtocolKey {
    file: &'static str,
    path: &'static [&'static str],
}

const MODERN_KEY: ProxyProtocolKey = ProxyProtocolKey {
    file: PAPER_GLOBAL_FILE,
    path: &["proxies", "proxy-protocol"],
};
const LEGACY_KEY: ProxyProtocolKey = ProxyProtocolKey {
    file: LEGACY_PAPER_FILE,
    path: &["settings", "proxy-protocol"],
};

fn sidecar_path(directory: &Path) -> PathBuf {
    directory.join(SIDECAR_FILE)
}

fn relative_path(directory: &Path, file: &str) -> PathBuf {
    file.split('/')
        .fold(directory.to_path_buf(), |path, part| path.join(part))
}

fn read_text(path: &Path, name: &str) -> Result<Option<String>, String> {
    match fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| format!("{name} is not UTF-8 text.")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(file_read_error(name, &err)),
    }
}

fn is_true(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
}

/// `(major, minor)` of a Minecraft version (`1.21.4` → (1, 21), `26.1` → (26, 1)).
fn version_triple(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.trim().split(['.', '-', ' ']);
    let major = parts.next()?.parse().ok()?;
    let mut next = || parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    let minor = next();
    let patch = next();
    Some((major, minor, patch))
}

/// The first Minecraft version with Paper builds that read a PROXY protocol
/// header (added in April 2022, during 1.18.2).
const FIRST_PROXY_PROTOCOL_VERSION: (u32, u32, u32) = (1, 18, 2);

/// Whether a server can sit behind the relay this run, and which Paper config
/// key to turn on. The reason it can't reads as the end of "Seamless wake is
/// off for this run: …".
pub(in crate::app) fn plan_server_files(
    directory: &Path,
    minecraft_version: &str,
    launch_flags: &[String],
) -> Result<ProxyProtocolKey, String> {
    // The server would read its config from somewhere mserve doesn't rewrite.
    if let Some(flag) = launch_flags
        .iter()
        .find(|flag| overrides_server_files(flag))
    {
        return Err(format!(
            "the launch flag \"{}\" sets the server's port, address or config files, so mserve can't point the server at the relay.",
            flag.trim()
        ));
    }
    let modern = read_text(
        &relative_path(directory, PAPER_GLOBAL_FILE),
        PAPER_GLOBAL_FILE,
    )?;
    let legacy = read_text(&directory.join(LEGACY_PAPER_FILE), LEGACY_PAPER_FILE)?;
    let spigot = read_text(&directory.join(SPIGOT_FILE), SPIGOT_FILE)?;

    let behind_proxy = modern.as_deref().is_some_and(|text| {
        is_true(get_scalar(text, &["proxies", "velocity", "enabled"]).as_deref())
    }) || legacy.as_deref().is_some_and(|text| {
        is_true(get_scalar(text, &["settings", "velocity-support", "enabled"]).as_deref())
    }) || spigot
        .as_deref()
        .is_some_and(|text| is_true(get_scalar(text, &["settings", "bungeecord"]).as_deref()));
    if behind_proxy {
        return Err(
            "the server is set up to run behind a proxy (Velocity or BungeeCord forwarding is on)."
                .to_string(),
        );
    }

    let version = version_triple(minecraft_version);
    if version.is_some_and(|version| version < FIRST_PROXY_PROTOCOL_VERSION) {
        return Err(format!(
            "Paper for Minecraft {} can't tell mserve's relay apart from players (it needs 1.18.2 or newer).",
            minecraft_version.trim()
        ));
    }

    let key = match (&modern, &legacy) {
        (Some(_), _) => MODERN_KEY,
        (None, Some(_)) => LEGACY_KEY,
        // Never started: modern Paper fills in a global config that has only
        // this key. An older one needs to write its paper.yml first.
        (None, None) => match version {
            Some(version) if version < (1, 19, 0) => {
                return Err(
                    "Paper has not created its config files yet. It starts working after the server has run once."
                        .to_string(),
                );
            }
            _ => MODERN_KEY,
        },
    };
    let text = if key == MODERN_KEY { &modern } else { &legacy };
    if text
        .as_deref()
        .is_some_and(|text| is_true(get_scalar(text, key.path).as_deref()))
    {
        return Err(format!(
            "proxy-protocol is already on in {}, so another proxy is in front of this server.",
            key.file
        ));
    }
    Ok(key)
}

/// A launch flag that sets the port or address the server binds, or makes it
/// read server.properties or Paper's config from another place. The relay
/// rewrites those files, so such a flag would leave the server on the public
/// port (or reading files mserve never touched).
fn overrides_server_files(flag: &str) -> bool {
    let flag = flag.trim();
    let name = flag.split('=').next().unwrap_or(flag);
    let long = matches!(
        name,
        "--port"
            | "--host"
            | "--server-ip"
            | "--config"
            | "--paper-settings-directory"
            | "--paper-dir"
            | "--paper"
            | "--paper-settings"
    );
    // A short port option also takes the value glued on (`-p25566`).
    let short = matches!(name, "-p" | "-h" | "-c")
        || flag
            .strip_prefix("-p")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    long || short || flag.contains("paper.settings.directory")
}

fn read_sidecar(directory: &Path) -> Result<Option<RelaySidecar>, String> {
    let Some(text) = read_text(&sidecar_path(directory), SIDECAR_FILE)? else {
        return Ok(None);
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|err| format!("{SIDECAR_FILE} could not be read ({err})."))
}

/// Whether a relayed run's rewrite is (still) in place.
pub(in crate::app) fn has_relay_sidecar(directory: &Path) -> bool {
    sidecar_path(directory).is_file()
}

/// Records the user's values, then points the server at `internal_port` on
/// loopback with PROXY protocol on. Anything already rewritten is put back when
/// a later step fails.
pub(in crate::app) fn rewrite_server_files(
    directory: &Path,
    key: ProxyProtocolKey,
    public_port: u16,
    internal_port: u16,
) -> Result<(), String> {
    let _guard = SIDECAR_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // A rewrite left from an earlier run goes first, so the values recorded
    // below are the user's.
    restore_locked(directory)?;

    let yaml_path = relative_path(directory, key.file);
    let yaml = read_text(&yaml_path, key.file)?;
    let sidecar = RelaySidecar {
        public_port,
        internal_port,
        server_port: Rewrite {
            original: read_raw_property(directory, "server-port"),
            written: internal_port.to_string(),
        },
        server_ip: Rewrite {
            original: read_raw_property(directory, "server-ip"),
            written: BACKEND_HOST.to_string(),
        },
        proxy_protocol: YamlRewrite {
            file: key.file.to_string(),
            path: key.path.iter().map(ToString::to_string).collect(),
            original: yaml.as_deref().and_then(|text| get_scalar(text, key.path)),
            written: "true".to_string(),
        },
    };
    let updated_yaml = set_scalar(yaml.as_deref().unwrap_or_default(), key.path, "true")
        .map_err(|err| format!("{} could not be changed: {err}", key.file))?;

    let bytes = serde_json::to_vec_pretty(&sidecar).map_err(|err| err.to_string())?;
    replace_file(&sidecar_path(directory), &bytes)
        .map_err(|err| file_write_error(SIDECAR_FILE, &err))?;

    let rewrite = || -> Result<(), String> {
        apply_properties(
            directory,
            &[
                ("server-port", internal_port.to_string()),
                ("server-ip", BACKEND_HOST.to_string()),
            ],
        )?;
        if let Some(parent) = yaml_path.parent() {
            fs::create_dir_all(parent).map_err(|err| file_write_error(key.file, &err))?;
        }
        replace_file(&yaml_path, updated_yaml.as_bytes())
            .map_err(|err| file_write_error(key.file, &err))
    };
    rewrite().inspect_err(|_| {
        let _ = restore_locked(directory);
    })
}

/// Puts the user's values back from the sidecar and removes it. `Ok(false)`
/// when there was nothing to restore. On an error the sidecar stays, so a later
/// call tries again.
pub(in crate::app) fn restore_server_files(directory: &Path) -> Result<bool, String> {
    let _guard = SIDECAR_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    restore_locked(directory)
}

fn restore_locked(directory: &Path) -> Result<bool, String> {
    let Some(sidecar) = read_sidecar(directory)? else {
        return Ok(false);
    };
    put_back_values(directory, &sidecar)?;
    match fs::remove_file(sidecar_path(directory)) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(err) => Err(file_write_error(SIDECAR_FILE, &err)),
    }
}

/// The value a restore writes back for a property.
fn restored_property(key: &str, rewrite: &Rewrite, public_port: u16) -> String {
    match (&rewrite.original, key) {
        (Some(original), _) => escape_property_value(original),
        // A missing port meant Minecraft's default, which is the public port.
        (None, "server-port") => public_port.to_string(),
        (None, _) => String::new(),
    }
}

/// The property updates that undo the rewrite in `text` (decoded
/// server.properties), for keys that still hold what mserve wrote.
fn property_restores(text: &str, sidecar: &RelaySidecar) -> Vec<(&'static str, String)> {
    [
        ("server-port", &sidecar.server_port),
        ("server-ip", &sidecar.server_ip),
    ]
    .into_iter()
    .filter(|(key, rewrite)| property_value(text, key).as_deref() == Some(&rewrite.written))
    .map(|(key, rewrite)| (key, restored_property(key, rewrite, sidecar.public_port)))
    .collect()
}

/// Turns `proxy-protocol` back to the user's value in `text`, when it is still
/// on. `None` when nothing changes.
fn yaml_restore(text: &str, path: &[&str], original: Option<&str>) -> Option<String> {
    if !is_true(get_scalar(text, path).as_deref()) {
        return None;
    }
    set_scalar(text, path, original.unwrap_or("false")).ok()
}

/// The Paper configs a relayed run turned `proxy-protocol` on in, each with the
/// path of its key.
fn rewritten_yaml_keys(sidecar: &RelaySidecar) -> Vec<(&str, Vec<&str>)> {
    let rewrite = &sidecar.proxy_protocol;
    let path = rewrite.path.iter().map(String::as_str).collect();
    let mut keys = vec![(rewrite.file.as_str(), path)];
    // A Paper update since moved paper.yml's value into the global config.
    if rewrite.file == LEGACY_PAPER_FILE {
        keys.push((PAPER_GLOBAL_FILE, MODERN_KEY.path.to_vec()));
    }
    keys
}

/// Undoes the rewrite in the copies of the server's files under `target` (the
/// server directory itself, or a backup of it).
fn put_back_values(target: &Path, sidecar: &RelaySidecar) -> Result<(), String> {
    let properties = match fs::read(target.join(PROPERTIES_FILE)) {
        Ok(bytes) => Some(decode_properties(&bytes)?.0),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(file_read_error(PROPERTIES_FILE, &err)),
    };
    if let Some(text) = properties {
        let updates = property_restores(&text, sidecar);
        if !updates.is_empty() {
            apply_properties(target, &updates)?;
        }
    }

    let original = sidecar.proxy_protocol.original.as_deref();
    for (file, key_path) in rewritten_yaml_keys(sidecar) {
        let file_path = relative_path(target, file);
        let Some(text) = read_text(&file_path, file)? else {
            continue;
        };
        if let Some(updated) = yaml_restore(&text, &key_path, original) {
            replace_file(&file_path, updated.as_bytes())
                .map_err(|err| file_write_error(file, &err))?;
        }
    }
    Ok(())
}

/// A backup copied while a relayed run was up holds the rewritten files. This
/// puts the user's values into the copy, so restoring it never brings back the
/// internal port or PROXY protocol. Best-effort.
pub(in crate::app) fn user_values_in_copy(directory: &Path, copy: &Path) -> Result<(), String> {
    let Some(sidecar) = read_sidecar(directory)? else {
        return Ok(());
    };
    put_back_values(copy, &sidecar)
}

/// server.properties text (decoded) as the user set it: during a relayed run
/// the editors show the public port and the user's `server-ip`, not what mserve
/// wrote for the run.
pub(in crate::app) fn user_view_of_properties(directory: &Path, text: &str) -> String {
    let Ok(Some(sidecar)) = read_sidecar(directory) else {
        return text.to_string();
    };
    with_properties(text, &property_restores(text, &sidecar))
}

/// The config file `name` (relative to the server directory) as the user set it:
/// during a relayed run, Paper's config has their `proxy-protocol` rather than
/// the one mserve turned on. These are the exact bytes the end of the run puts
/// back, so an edit made from them still matches the file then. With an
/// unreadable sidecar, the file is returned as it is.
pub(in crate::app) fn read_user_config_file(directory: &Path, name: &str) -> io::Result<Vec<u8>> {
    let path = relative_path(directory, name);
    if ![PAPER_GLOBAL_FILE, LEGACY_PAPER_FILE].contains(&name) {
        return fs::read(path);
    }
    // Held for both reads: a run that ends in between would remove the sidecar
    // and leave mserve's value looking like the user's.
    let _guard = SIDECAR_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let bytes = fs::read(path)?;
    let Ok(Some(sidecar)) = read_sidecar(directory) else {
        return Ok(bytes);
    };
    let original = sidecar.proxy_protocol.original.as_deref();
    let restored = std::str::from_utf8(&bytes).ok().and_then(|text| {
        rewritten_yaml_keys(&sidecar)
            .into_iter()
            .find(|(file, _)| *file == name)
            .and_then(|(_, path)| yaml_restore(text, &path, original))
    });
    Ok(restored.map_or(bytes, String::into_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAPER_GLOBAL: &str =
        "_version: 29\nproxies:\n  proxy-protocol: false\n  velocity:\n    enabled: false\n";

    fn server_dir(properties: &str, paper_global: Option<&str>) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(PROPERTIES_FILE), properties).unwrap();
        if let Some(text) = paper_global {
            fs::create_dir_all(dir.path().join("config")).unwrap();
            fs::write(relative_path(dir.path(), PAPER_GLOBAL_FILE), text).unwrap();
        }
        dir
    }

    fn read(dir: &Path, file: &str) -> String {
        fs::read_to_string(relative_path(dir, file)).unwrap()
    }

    #[test]
    fn a_relayed_run_rewrites_the_files_and_its_end_puts_the_users_values_back() {
        let properties = "motd=Hi\nserver-port=25570\nserver-ip=192.168.1.10\n";
        let dir = server_dir(properties, Some(PAPER_GLOBAL));
        let key = plan_server_files(dir.path(), "1.21.4", &[]).unwrap();
        assert_eq!(key, MODERN_KEY);

        rewrite_server_files(dir.path(), key, 25570, 51234).unwrap();
        assert!(has_relay_sidecar(dir.path()));
        assert_eq!(
            read(dir.path(), PROPERTIES_FILE),
            "motd=Hi\nserver-port=51234\nserver-ip=127.0.0.1\n"
        );
        assert_eq!(
            read(dir.path(), PAPER_GLOBAL_FILE),
            PAPER_GLOBAL.replace("proxy-protocol: false", "proxy-protocol: true")
        );

        // The editors keep showing the user's values meanwhile.
        let view = user_view_of_properties(dir.path(), &read(dir.path(), PROPERTIES_FILE));
        assert_eq!(view, properties);

        assert!(restore_server_files(dir.path()).unwrap());
        assert_eq!(read(dir.path(), PROPERTIES_FILE), properties);
        assert_eq!(read(dir.path(), PAPER_GLOBAL_FILE), PAPER_GLOBAL);
        assert!(!has_relay_sidecar(dir.path()));
        // Nothing left to do the second time.
        assert!(!restore_server_files(dir.path()).unwrap());
    }

    #[test]
    fn a_crash_mid_run_is_undone_by_the_next_rewrite_and_missing_keys_come_back_empty() {
        // No server-ip and no proxy-protocol key at all.
        let dir = server_dir("server-port=25565\n", Some("_version: 29\n"));
        rewrite_server_files(dir.path(), MODERN_KEY, 25565, 40001).unwrap();
        // mserve died here. The server rewrote server.properties on boot.
        fs::write(
            dir.path().join(PROPERTIES_FILE),
            "#Minecraft server properties\nserver-ip=127.0.0.1\nserver-port=40001\n",
        )
        .unwrap();

        // The next start records the user's values again, not the leftovers.
        rewrite_server_files(dir.path(), MODERN_KEY, 25565, 40002).unwrap();
        assert!(read(dir.path(), PROPERTIES_FILE).contains("server-port=40002"));
        restore_server_files(dir.path()).unwrap();
        assert_eq!(
            read(dir.path(), PROPERTIES_FILE),
            "#Minecraft server properties\nserver-ip=\nserver-port=25565\n"
        );
        assert_eq!(
            get_scalar(&read(dir.path(), PAPER_GLOBAL_FILE), MODERN_KEY.path).as_deref(),
            Some("false")
        );
    }

    #[test]
    fn a_value_changed_on_purpose_since_the_rewrite_is_left_alone() {
        let dir = server_dir("server-port=25565\n", Some(PAPER_GLOBAL));
        rewrite_server_files(dir.path(), MODERN_KEY, 25565, 40001).unwrap();
        apply_properties(dir.path(), &[("server-port", "25999".to_string())]).unwrap();
        restore_server_files(dir.path()).unwrap();
        let text = read(dir.path(), PROPERTIES_FILE);
        assert!(text.contains("server-port=25999"), "{text}");
        assert!(text.contains("server-ip=\n"), "{text}");
    }

    #[test]
    fn a_server_that_already_uses_proxy_protocol_or_forwarding_is_not_relayed() {
        let own_proxy = server_dir("", Some("proxies:\n  proxy-protocol: true\n"));
        let err = plan_server_files(own_proxy.path(), "1.21.4", &[]).unwrap_err();
        assert!(err.contains("already on"), "{err}");
        // Its value is never touched.
        assert_eq!(
            read(own_proxy.path(), PAPER_GLOBAL_FILE),
            "proxies:\n  proxy-protocol: true\n"
        );

        let velocity = server_dir("", Some("proxies:\n  velocity:\n    enabled: true\n"));
        assert!(plan_server_files(velocity.path(), "1.21.4", &[]).is_err());

        let bungee = server_dir("", None);
        fs::write(
            bungee.path().join(SPIGOT_FILE),
            "settings:\n  bungeecord: true\n",
        )
        .unwrap();
        assert!(plan_server_files(bungee.path(), "1.21.4", &[]).is_err());
    }

    #[test]
    fn older_paper_uses_paper_yml_and_a_fresh_server_gets_the_global_config() {
        let legacy = server_dir("", None);
        fs::write(
            legacy.path().join(LEGACY_PAPER_FILE),
            "settings:\n  proxy-protocol: false\n",
        )
        .unwrap();
        // Paper before 1.18.2 can't read the header at all.
        for old in ["1.16.5", "1.18.1"] {
            assert!(plan_server_files(legacy.path(), old, &[]).is_err(), "{old}");
        }
        let key = plan_server_files(legacy.path(), "1.18.2", &[]).unwrap();
        assert_eq!(key, LEGACY_KEY);
        rewrite_server_files(legacy.path(), key, 25565, 40001).unwrap();
        assert_eq!(
            read(legacy.path(), LEGACY_PAPER_FILE),
            "settings:\n  proxy-protocol: true\n"
        );
        // A jar update since migrated it into the global config: both go back.
        fs::create_dir_all(legacy.path().join("config")).unwrap();
        fs::write(
            relative_path(legacy.path(), PAPER_GLOBAL_FILE),
            "proxies:\n  proxy-protocol: true\n",
        )
        .unwrap();
        restore_server_files(legacy.path()).unwrap();
        assert_eq!(
            read(legacy.path(), LEGACY_PAPER_FILE),
            "settings:\n  proxy-protocol: false\n"
        );
        assert_eq!(
            read(legacy.path(), PAPER_GLOBAL_FILE),
            "proxies:\n  proxy-protocol: false\n"
        );

        let fresh = server_dir("", None);
        assert_eq!(
            plan_server_files(fresh.path(), "26.1", &[]).unwrap(),
            MODERN_KEY
        );
        rewrite_server_files(fresh.path(), MODERN_KEY, 25565, 40001).unwrap();
        assert_eq!(
            read(fresh.path(), PAPER_GLOBAL_FILE),
            "proxies:\n  proxy-protocol: true\n"
        );
        assert!(plan_server_files(server_dir("", None).path(), "1.18.2", &[]).is_err());
    }

    #[test]
    fn launch_flags_that_set_the_port_or_config_files_rule_the_relay_out() {
        let dir = server_dir("", Some(PAPER_GLOBAL));
        for flags in [
            vec!["--paper-settings-directory=cfg"],
            vec!["-Dpaper.settings.directory=cfg"],
            vec!["--config", "other.properties"],
            vec!["-c", "other.properties"],
            vec!["--port", "25570"],
            vec!["-p25570"],
            vec!["--host=0.0.0.0"],
        ] {
            let flags: Vec<String> = flags.into_iter().map(String::from).collect();
            assert!(
                plan_server_files(dir.path(), "1.21.4", &flags).is_err(),
                "{flags:?}"
            );
        }
        let ordinary: Vec<String> = [
            "-XX:+UseG1GC",
            "nogui",
            "--nogui",
            "-o",
            "false",
            "--plugins",
            "plugins",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert!(plan_server_files(dir.path(), "1.21.4", &ordinary).is_ok());
    }

    #[test]
    fn a_backup_copy_gets_the_users_values() {
        let dir = server_dir("server-port=25565\n", Some(PAPER_GLOBAL));
        rewrite_server_files(dir.path(), MODERN_KEY, 25565, 40001).unwrap();
        let copy = tempfile::tempdir().unwrap();
        fs::copy(
            dir.path().join(PROPERTIES_FILE),
            copy.path().join(PROPERTIES_FILE),
        )
        .unwrap();
        fs::create_dir_all(copy.path().join("config")).unwrap();
        fs::copy(
            relative_path(dir.path(), PAPER_GLOBAL_FILE),
            relative_path(copy.path(), PAPER_GLOBAL_FILE),
        )
        .unwrap();

        user_values_in_copy(dir.path(), copy.path()).unwrap();
        assert_eq!(
            read(copy.path(), PROPERTIES_FILE),
            "server-port=25565\nserver-ip=\n"
        );
        assert_eq!(read(copy.path(), PAPER_GLOBAL_FILE), PAPER_GLOBAL);
        // The live server keeps its rewrite.
        assert!(read(dir.path(), PROPERTIES_FILE).contains("server-port=40001"));
    }
}
