mod hosting_choice;
mod json_file;
mod provider;
mod sanitize;
mod whitelist_join_prompt;

use super::super::SyncedMserveConfig;
use super::RAM_MODE_AUTO;
use super::proxy_config::ProxyKind;
use super::server_properties::read_property;
use std::fs;
use std::io::Read;
use std::path::Path;

pub(in crate::app) use hosting_choice::*;
pub(in crate::app) use json_file::*;
pub(in crate::app) use provider::*;
pub(in crate::app) use sanitize::*;
pub(in crate::app) use whitelist_join_prompt::*;

const ALL_SUPPORTED_TELEMETRY: [&str; 7] =
    ["list", "tps", "version", "online", "ram", "cpu", "provider"];

pub(in crate::app) fn default_auto_backup() -> Vec<String> {
    vec![]
}

pub(in crate::app) const BACKUP_SCOPE_ITEMS: [&str; 4] = ["worlds", "plugins", "mods", "configs"];

pub(in crate::app) fn default_backup_policy() -> String {
    "smart".to_string()
}

pub(in crate::app) fn default_backup_scope() -> Vec<String> {
    vec!["worlds".to_string()]
}

pub(in crate::app) fn normalize_backup_policy(raw: Option<&str>) -> String {
    match raw.map(str::trim) {
        Some("simple") => "simple".to_string(),
        _ => default_backup_policy(),
    }
}

/// Keeps only known scope items (in canonical order, deduped). An empty or
/// missing scope falls back to the default (worlds only) so a backup is never
/// silently empty.
pub(in crate::app) fn normalize_backup_scope(raw: Option<&[String]>) -> Vec<String> {
    let Some(items) = raw else {
        return default_backup_scope();
    };

    let output = BACKUP_SCOPE_ITEMS
        .iter()
        .filter(|known| items.iter().any(|item| item.trim() == **known))
        .map(std::string::ToString::to_string)
        .collect::<Vec<String>>();

    if output.is_empty() {
        default_backup_scope()
    } else {
        output
    }
}

/// Backup storage limit (GB) when none is given. The UI recommends one sized
/// from the drive; mirrored by `DEFAULT_STORAGE_LIMIT_GB` in
/// `src/lib/mserve-consts.ts`.
pub(in crate::app) const DEFAULT_STORAGE_LIMIT_GB: u32 = 50;

pub(in crate::app) fn default_custom_flags() -> Vec<String> {
    vec![]
}

pub(in crate::app) fn default_supported_telemetry() -> Vec<String> {
    ALL_SUPPORTED_TELEMETRY
        .iter()
        .map(std::string::ToString::to_string)
        .collect()
}

pub(in crate::app) fn default_telemetry_host() -> String {
    "127.0.0.1".to_string()
}

pub(in crate::app) fn detect_default_telemetry_port(directory: &Path) -> u16 {
    read_property(directory, "server-port")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0)
        .unwrap_or(25565)
}

/// The port a server from `provider_name` listens on according to its own files.
/// Only for a config without a `telemetry_port`: a saved one always wins.
pub(in crate::app) fn default_telemetry_port(directory: &Path, provider_name: &str) -> u16 {
    match ProxyKind::from_provider_name(provider_name) {
        Some(proxy) => proxy
            .read_bind(directory)
            .map_or_else(|| proxy.default_port(), |bind| bind.port),
        None => detect_default_telemetry_port(directory),
    }
}

/// mserve.json: `true` while a proxy's `telemetry_port` is the one mserve
/// assumed before the proxy had a config file, not one anyone chose (BUG-084).
/// Kept as written like any key the synced config doesn't list.
const PORT_ASSUMED_KEY: &str = "telemetry_port_assumed";

/// Marks a new Velocity proxy's port as assumed until it writes velocity.toml:
/// older versions generate 25577, newer ones 25565. Call after writing mserve.json.
pub(in crate::app) fn mark_assumed_proxy_port(
    directory: &Path,
    provider_name: &str,
) -> Result<(), String> {
    let velocity = ProxyKind::Velocity;
    if ProxyKind::from_provider_name(provider_name) != Some(velocity)
        || velocity.read_bind(directory).is_some()
    {
        return Ok(());
    }
    patch_mserve_json(directory, &[(PORT_ASSUMED_KEY, serde_json::json!(true))])
}

/// Once Velocity has generated velocity.toml, an assumed port follows its
/// `bind`. Returns that port the one time it does.
pub(in crate::app) fn follow_generated_proxy_port(directory: &Path) -> Option<u16> {
    let raw = fs::read_to_string(directory.join("mserve.json")).ok()?;
    let object = parse_mserve_top_level_object(&raw).ok()?;
    if object.get(PORT_ASSUMED_KEY)?.as_bool() != Some(true) {
        return None;
    }
    let bind = ProxyKind::Velocity.read_bind(directory)?;
    // Another port here was typed into the file by hand: that is a choice.
    let chosen = object
        .get("telemetry_port")
        .and_then(serde_json::Value::as_u64)
        != Some(u64::from(ProxyKind::Velocity.default_port()));
    let mut updates = vec![(PORT_ASSUMED_KEY, serde_json::json!(false))];
    if !chosen {
        updates.push(("telemetry_port", serde_json::json!(bind.port)));
    }
    patch_mserve_json(directory, &updates).ok()?;
    (!chosen).then_some(bind.port)
}

pub(in crate::app) fn sanitize_telemetry_host(raw: Option<&serde_json::Value>) -> String {
    raw.and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map_or_else(default_telemetry_host, std::string::ToString::to_string)
}

pub(in crate::app) fn sanitize_telemetry_port(
    directory: &Path,
    provider_name: &str,
    raw: Option<&serde_json::Value>,
) -> u16 {
    let parsed = raw
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| u16::try_from(value).ok())
        .filter(|value| *value > 0);

    parsed.unwrap_or_else(|| default_telemetry_port(directory, provider_name))
}

pub(in crate::app) fn generate_server_id() -> String {
    let stamp = chrono::Utc::now()
        .timestamp_nanos_opt()
        .unwrap_or_else(|| chrono::Utc::now().timestamp_micros());
    format!("srv-{stamp}")
}

/// Default sleeping-server MOTD (legacy-§ colors), shared by config defaults and
/// the runtime so a sleep-enabled server with no custom MOTD renders consistently.
pub(in crate::app) const DEFAULT_SLEEP_MOTD: &str = "§eSleeping. §7Join to wake this server";
/// Default idle window (minutes with no players) before a server sleeps.
pub(in crate::app) const DEFAULT_SLEEP_IDLE_MINUTES: u32 = 15;

pub(in crate::app) fn default_synced_config(directory: &Path) -> SyncedMserveConfig {
    let fallback_file =
        find_first_jar_file_name(directory).unwrap_or_else(|| "server.jar".to_string());
    let provider = default_provider_for_file(&fallback_file);
    SyncedMserveConfig {
        id: generate_server_id(),
        file: fallback_file,
        ram: 4.0,
        // A config mserve creates from scratch (import without mserve.json) sizes
        // itself; an existing file without the key keeps its fixed heap (below).
        ram_mode: RAM_MODE_AUTO.to_string(),
        storage_limit: DEFAULT_STORAGE_LIMIT_GB,
        auto_backup: default_auto_backup(),
        auto_backup_interval: 120,
        backup_policy: default_backup_policy(),
        backup_max_count: 0,
        backup_max_age_days: 0,
        backup_scope: default_backup_scope(),
        auto_restart: false,
        sleep_enabled: false,
        sleep_idle_minutes: DEFAULT_SLEEP_IDLE_MINUTES,
        sleep_motd: DEFAULT_SLEEP_MOTD.to_string(),
        custom_flags: default_custom_flags(),
        java_installation: None,
        telemetry_host: default_telemetry_host(),
        telemetry_port: default_telemetry_port(directory, &provider.name),
        provider,
        created_at: chrono::Local::now().to_rfc3339(),
        tunnel_enabled: false,
        tunnel_id: None,
        tunnel_address: None,
        upnp_enabled: false,
        rcon_enabled: true,
        hosting_choice: None,
        whitelist_join_prompt: WHITELIST_JOIN_PROMPT_UNTIL_HANDLED.to_string(),
    }
}

/// The jar a folder with none saved is launched with: a Fabric launcher if it
/// has one, since `server.jar` beside it is vanilla. Else the first by name, in
/// any case, so the choice doesn't depend on the order the file system lists.
pub(in crate::app) fn find_first_jar_file_name(directory: &Path) -> Option<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.to_lowercase().ends_with(".jar"))
        .collect();
    names.sort_by_cached_key(|name| (name.to_uppercase(), name.clone()));

    names
        .iter()
        .find(|name| is_fabric_launcher(directory, name))
        .or_else(|| names.first())
        .cloned()
}

/// A jar named for Fabric that starts a server: by a launcher's own file name,
/// or by its main class if renamed. Mods and the installer are named for it too.
fn is_fabric_launcher(directory: &Path, name: &str) -> bool {
    if infer_provider_from_jar_file(name).as_deref() != Some("fabric") {
        return false;
    }
    let lower = name.to_lowercase();
    lower == "fabric-server-launch.jar"
        || lower == "fabric-server-launcher.jar"
        || infer_fabric_launcher(name).is_some()
        || jar_main_class(&directory.join(name)).is_some_and(|class| {
            class == "net.fabricmc.installer.ServerLauncher"
                || class.ends_with(".FabricServerLauncher")
        })
}

fn jar_main_class(path: &Path) -> Option<String> {
    let mut archive = zip::ZipArchive::new(fs::File::open(path).ok()?).ok()?;
    let mut manifest = String::new();
    archive
        .by_name("META-INF/MANIFEST.MF")
        .ok()?
        .take(64 * 1024)
        .read_to_string(&mut manifest)
        .ok()?;
    // A manifest wraps long lines, and a continuation starts with a space.
    manifest
        .replace("\r\n ", "")
        .replace("\n ", "")
        .lines()
        .find_map(|line| line.strip_prefix("Main-Class:"))
        .map(|class| class.trim().to_string())
}

/// Keeps the known auto-backup triggers (`interval`, `on_close`, `on_start`),
/// deduped, in input order.
pub(in crate::app) fn normalize_auto_backup_modes(
    modes: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut output: Vec<String> = Vec::new();
    for mode in modes {
        if matches!(mode.as_str(), "interval" | "on_close" | "on_start") && !output.contains(&mode)
        {
            output.push(mode);
        }
    }
    output
}

pub(in crate::app) fn normalize_auto_backup(
    raw: Option<&serde_json::Value>,
) -> Option<Vec<String>> {
    let Some(value) = raw else {
        return Some(default_auto_backup());
    };

    let items = value.as_array()?;
    Some(normalize_auto_backup_modes(
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string)),
    ))
}

/// Trims the flags and drops repeated ones. A flag and the value after it count
/// as one, so two flags can have the same value. Mirrors `dedupeCustomFlags` in
/// `src/lib/server-flags-service.ts`.
pub(in crate::app) fn normalize_custom_flags(
    flags: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut entries = flags
        .into_iter()
        .map(|flag| flag.trim().to_string())
        .filter(|flag| !flag.is_empty())
        .peekable();
    let mut groups: Vec<Vec<String>> = Vec::new();
    while let Some(entry) = entries.next() {
        let mut group = vec![entry];
        if takes_separate_value(&group[0]) {
            group.extend(entries.next_if(|next| !next.starts_with('-')));
        }
        if !groups.contains(&group) {
            groups.push(group);
        }
    }
    groups.concat()
}

/// Whether the entry after this flag can be its value (`--world`, `lobby`).
fn takes_separate_value(flag: &str) -> bool {
    flag.starts_with('-')
        && !flag.starts_with("-X")
        && !flag.starts_with("-D")
        && !flag.contains(|c: char| c == '=' || c.is_whitespace())
}

pub(in crate::app) fn sanitize_custom_flags(raw: Option<&serde_json::Value>) -> Vec<String> {
    let Some(value) = raw else {
        return default_custom_flags();
    };

    let Some(items) = value.as_array() else {
        return default_custom_flags();
    };

    let flags = items
        .iter()
        .filter_map(|item| item.as_str().map(std::string::ToString::to_string));

    normalize_custom_flags(flags)
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::{Value, json};

    #[test]
    fn telemetry_port_tolerates_spaces_around_the_separator() {
        // Regression: the old hand-rolled parser required `server-port=`.
        let dir = std::env::temp_dir().join(format!("mserve-port-spaces-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("server.properties"), "server-port = 25570\n").unwrap();
        assert_eq!(super::detect_default_telemetry_port(&dir), 25570);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn telemetry_port_follows_the_effective_server_port() {
        let dir = tempfile::tempdir().unwrap();
        for (properties, port) in [
            ("server-port=25565\nserver-port=25570\n", 25570),
            // mserve ignores the space, although Minecraft doesn't.
            ("server-port=25570 \n", 25570),
            ("Server-Port=25570\n", 25565),
        ] {
            std::fs::write(dir.path().join("server.properties"), properties).unwrap();
            assert_eq!(
                detect_default_telemetry_port(dir.path()),
                port,
                "{properties}"
            );
        }
    }

    #[test]
    fn auto_backup_modes_keep_known_triggers_once() {
        assert_eq!(
            normalize_auto_backup_modes(vec![
                "on_start".to_string(),
                "bogus".to_string(),
                "interval".to_string(),
                "on_start".to_string(),
            ]),
            vec!["on_start".to_string(), "interval".to_string()]
        );
    }

    #[test]
    fn normalize_custom_flags_trims_and_dedupes() {
        let normalized = normalize_custom_flags(vec![
            " --nogui ".to_string(),
            " ".to_string(),
            "--nogui".to_string(),
            "--world-dir worlds/main".to_string(),
            "  --world-dir worlds/main  ".to_string(),
        ]);

        assert_eq!(
            normalized,
            vec!["--nogui".to_string(), "--world-dir worlds/main".to_string()]
        );
    }

    #[test]
    fn normalize_custom_flags_keeps_a_value_two_flags_share() {
        // BUG-096
        let normalized = |flags: &[&str]| {
            normalize_custom_flags(flags.iter().map(ToString::to_string)).join(" ")
        };
        for (flags, expected) in [
            (
                &["--universe", "worlds", "--world", "worlds"][..],
                "--universe worlds --world worlds",
            ),
            // The same flag with another value is the server's to judge.
            (
                &["--add-opens", "a=b", "--add-opens", "c=d"],
                "--add-opens a=b --add-opens c=d",
            ),
            (
                &["--world", "lobby", "--nogui", "--world", "lobby"],
                "--world lobby --nogui",
            ),
            (
                &["-XX:+UseG1GC", "nogui", "-XX:+UseG1GC", "nogui"],
                "-XX:+UseG1GC nogui",
            ),
            (
                &["--nogui", "--port", "25570", "--nogui"],
                "--nogui --port 25570",
            ),
        ] {
            assert_eq!(normalized(flags), expected);
        }
    }

    #[test]
    fn sanitize_custom_flags_defaults_when_missing() {
        assert_eq!(sanitize_custom_flags(None), default_custom_flags());
    }

    #[test]
    fn sanitize_custom_flags_defaults_when_not_array() {
        let value = json!("--nogui");
        assert_eq!(sanitize_custom_flags(Some(&value)), default_custom_flags());
    }

    #[test]
    fn sanitize_custom_flags_preserves_explicit_empty_array() {
        let value = json!([]);
        assert!(sanitize_custom_flags(Some(&value)).is_empty());
    }

    #[test]
    fn a_fresh_default_config_sizes_itself() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(default_synced_config(dir.path()).ram_mode, "auto");
    }

    #[test]
    fn a_proxy_port_comes_from_its_own_config_file() {
        // BUG-059: the port was read from server.properties, which proxies never
        // read, so every proxy was taken to listen on 25565.
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("velocity.jar"), b"").unwrap();
        fs::write(dir.path().join("server.properties"), "server-port=25570\n").unwrap();
        fs::write(
            dir.path().join("velocity.toml"),
            "bind = \"0.0.0.0:25580\"\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("config.yml"),
            "listeners:\n- host: 0.0.0.0:25581\n",
        )
        .unwrap();

        assert_eq!(default_telemetry_port(dir.path(), "velocity"), 25580);
        assert_eq!(default_telemetry_port(dir.path(), "bungeecord"), 25581);
        assert_eq!(default_telemetry_port(dir.path(), "waterfall"), 25581);
        assert_eq!(default_telemetry_port(dir.path(), "paper"), 25570);
        // Import without an mserve.json, where the jar names the provider.
        assert_eq!(default_synced_config(dir.path()).telemetry_port, 25580);

        // mserve.json without a port, then with one the user chose.
        let mut object = json!({ "provider": { "name": "bungeecord" } });
        let port = |object: &Value| {
            sanitize_mserve_value_config(dir.path(), object.as_object().unwrap()).telemetry_port
        };
        assert_eq!(port(&object), 25581);
        object["telemetry_port"] = json!(25590);
        assert_eq!(port(&object), 25590);
    }

    /// A proxy as mserve sets it up, before its first start.
    fn new_proxy(jar: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(jar), b"").unwrap();
        let config = default_synced_config(dir.path());
        write_synced_mserve_json(dir.path(), &config).unwrap();
        mark_assumed_proxy_port(dir.path(), &config.provider.name).unwrap();
        dir
    }

    fn generate_velocity_toml(directory: &Path, port: u16) {
        fs::write(
            directory.join("velocity.toml"),
            format!("bind = \"0.0.0.0:{port}\"\n"),
        )
        .unwrap();
    }

    fn saved_port(directory: &Path) -> Value {
        let raw = fs::read_to_string(directory.join("mserve.json")).unwrap();
        serde_json::from_str::<Value>(&raw).unwrap()["telemetry_port"].clone()
    }

    #[test]
    fn an_assumed_proxy_port_follows_the_generated_bind_once() {
        // BUG-084
        let dir = new_proxy("velocity.jar");
        assert_eq!(follow_generated_proxy_port(dir.path()), None);

        generate_velocity_toml(dir.path(), 25577);
        assert_eq!(follow_generated_proxy_port(dir.path()), Some(25577));
        assert_eq!(saved_port(dir.path()), json!(25577));

        generate_velocity_toml(dir.path(), 25580);
        assert_eq!(follow_generated_proxy_port(dir.path()), None);
        assert_eq!(saved_port(dir.path()), json!(25577));
    }

    #[test]
    fn a_chosen_proxy_port_does_not_follow_the_bind() {
        // BUG-084
        let set_port = |directory: &Path, port: u16| {
            patch_mserve_json(directory, &[("telemetry_port", json!(port))]).unwrap();
        };
        let save_port = |directory: &Path, port: u16| {
            let mut config = default_synced_config(directory);
            config.telemetry_port = port;
            write_synced_mserve_json(directory, &config).unwrap();
        };
        let stays = |directory: &Path, port: u16| {
            generate_velocity_toml(directory, 25577);
            assert_eq!(follow_generated_proxy_port(directory), None);
            assert_eq!(saved_port(directory), json!(port));
        };

        let dir = new_proxy("velocity.jar");
        set_port(dir.path(), 25570);
        stays(dir.path(), 25570);

        // Chosen, then set back to the value mserve had assumed.
        let dir = new_proxy("velocity.jar");
        set_port(dir.path(), 25570);
        set_port(dir.path(), 25565);
        stays(dir.path(), 25565);

        let dir = new_proxy("velocity.jar");
        save_port(dir.path(), 25570);
        save_port(dir.path(), 25565);
        stays(dir.path(), 25565);

        // Typed into mserve.json by hand, so no save saw it change.
        let dir = new_proxy("velocity.jar");
        let path = dir.path().join("mserve.json");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replace("25565", "25570")).unwrap();
        stays(dir.path(), 25570);

        // Set up before mserve marked assumed ports.
        let dir = new_proxy("velocity.jar");
        let config = default_synced_config(dir.path());
        fs::remove_file(dir.path().join("mserve.json")).unwrap();
        write_synced_mserve_json(dir.path(), &config).unwrap();
        stays(dir.path(), 25565);
    }

    #[test]
    fn a_proxy_without_a_bind_uses_its_own_default_port() {
        // BUG-059
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(default_telemetry_port(dir.path(), "velocity"), 25565);
        assert_eq!(default_telemetry_port(dir.path(), "bungeecord"), 25577);
        assert_eq!(default_telemetry_port(dir.path(), "paper"), 25565);
        fs::write(dir.path().join("config.yml"), "listeners: [\n").unwrap();
        assert_eq!(default_telemetry_port(dir.path(), "waterfall"), 25577);
    }

    /// A jar with only a manifest, wrapped at 72 bytes a line as Java writes it.
    fn write_jar(path: &Path, main_class: &str) {
        use std::io::Write;

        let mut line = format!("Main-Class: {main_class}");
        let mut manifest = "Manifest-Version: 1.0\r\n".to_string();
        while line.len() > 70 {
            let rest = line.split_off(70);
            manifest.push_str(&line);
            manifest.push_str("\r\n");
            line = format!(" {rest}");
        }
        manifest.push_str(&line);
        manifest.push_str("\r\n\r\n");

        let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        writer
            .start_file(
                "META-INF/MANIFEST.MF",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(manifest.as_bytes()).unwrap();
        writer.finish().unwrap();
    }

    const VANILLA_MAIN: &str = "net.minecraft.bundler.Main";
    const FABRIC_META_MAIN: &str = "net.fabricmc.installer.ServerLauncher";

    #[test]
    fn a_fabric_launcher_wins_over_the_vanilla_jar_beside_it() {
        // BUG-142: the first jar was taken, here the vanilla one.
        for (launcher, main_class) in [
            ("start-fabric.jar", FABRIC_META_MAIN),
            // The installer's launch jar, renamed. The class name wraps.
            (
                "start-fabric.jar",
                "net.fabricmc.loader.impl.launch.server.FabricServerLauncher",
            ),
            (
                "start-fabric.jar",
                "net.fabricmc.loader.launch.server.FabricServerLauncher",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            write_jar(&dir.path().join("server.jar"), VANILLA_MAIN);
            write_jar(&dir.path().join(launcher), main_class);

            let config = default_synced_config(dir.path());
            assert_eq!(config.file, launcher, "{main_class}");
            assert_eq!(config.provider.name, "fabric", "{main_class}");
        }
    }

    #[test]
    fn a_fabric_launcher_is_known_by_its_own_name() {
        for launcher in [
            "fabric-server-launch.jar",
            "Fabric-Server-Launcher.jar",
            "fabric-server-mc.1.21.1-loader.0.16.9-launcher.1.0.1.jar",
        ] {
            let dir = tempfile::tempdir().unwrap();
            // Sorts before every launcher name.
            std::fs::write(dir.path().join("custom.jar"), "").unwrap();
            std::fs::write(dir.path().join(launcher), "").unwrap();

            assert_eq!(
                find_first_jar_file_name(dir.path()).as_deref(),
                Some(launcher)
            );
        }
    }

    #[test]
    fn without_a_fabric_launcher_the_first_jar_by_name_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        write_jar(&dir.path().join("server.jar"), VANILLA_MAIN);
        // Named after Fabric, but neither starts a server.
        write_jar(
            &dir.path().join("start-fabric-installer.jar"),
            "net.fabricmc.installer.Main",
        );
        std::fs::write(dir.path().join("tool-for-fabric.jar"), "not a zip").unwrap();

        assert_eq!(
            find_first_jar_file_name(dir.path()).as_deref(),
            Some("server.jar")
        );
        // Upper and lower case sort together, as NTFS lists them.
        std::fs::write(dir.path().join("Paper.jar"), "").unwrap();
        std::fs::write(dir.path().join("alpha.jar"), "").unwrap();
        assert_eq!(
            find_first_jar_file_name(dir.path()).as_deref(),
            Some("alpha.jar")
        );
    }

    #[test]
    fn a_saved_jar_wins_over_a_fabric_launcher() {
        let dir = tempfile::tempdir().unwrap();
        write_jar(&dir.path().join("server.jar"), VANILLA_MAIN);
        write_jar(&dir.path().join("start-fabric.jar"), FABRIC_META_MAIN);

        let object = json!({ "file": "server.jar" });
        let config = sanitize_mserve_value_config(dir.path(), object.as_object().unwrap());
        assert_eq!(config.file, "server.jar");
    }
}
