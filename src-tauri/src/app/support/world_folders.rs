//! Where a server keeps its worlds. `worlds_directory` is the one answer the
//! world scan, uploads, toggles and deletes use; `level_directory` builds on it.
//! Backups use `server_world_container`, which tells a container apart from the
//! server folder. `world_folders/subfolders.rs` finds worlds kept in subfolders.

use super::super::RuntimeServerConfig;
use super::mserve_config::normalize_provider_name;
use super::proxy_config::yaml_scalar;
use super::{get_runtime_config, read_property};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The folder that holds the server's world folders: the server folder itself,
/// or the world container its launch flags or config set, which can lie outside
/// the server folder.
pub(in crate::app) fn worlds_directory(directory: &Path) -> PathBuf {
    container_not_below(directory).unwrap_or_else(|| directory.join(world_container(directory)))
}

/// The folder of the server's main world, where the server loads datapacks
/// from: the level the server really loads (see `level_name`) inside
/// `worlds_directory`. `.` and `..` are resolved lexically, and a value that
/// would leave the server folder, or a container outside it, (absolute, too many
/// `..`) falls back to `world`.
pub(in crate::app) fn level_directory(directory: &Path) -> PathBuf {
    if let Some(container) = container_not_below(directory) {
        let level = path_inside(Path::new(&level_name(directory, directory)))
            .filter(|level| !level.as_os_str().is_empty())
            .unwrap_or_else(|| PathBuf::from("world"));
        return container.join(level);
    }
    let container = world_container(directory);
    let level = path_inside(&container.join(level_name(directory, directory)))
        .filter(|level| *level != container)
        .unwrap_or_else(|| container.join("world"));
    directory.join(level)
}

/// The world container when it isn't given as a path below the server folder:
/// one outside it, or an absolute one.
fn container_not_below(directory: &Path) -> Option<PathBuf> {
    server_world_container(directory, |file| directory.join(file))
        .filter(|_| world_container(directory).as_os_str().is_empty())
}

/// The world container, relative to the server folder. Empty (the server folder
/// itself) when none is set or `container_not_below` has it.
fn world_container(directory: &Path) -> PathBuf {
    get_runtime_config(directory)
        .ok()
        .and_then(|config| configured_container(&config, |file| directory.join(file)))
        .and_then(|value| path_inside(Path::new(&value)))
        .unwrap_or_default()
}

/// The folder the server really keeps its worlds in when that isn't the server
/// folder, also when it lies outside it. Absolute, with `.` and `..` resolved
/// lexically. `config_file` says where to read each config file from, so a
/// restore can ask about the settings it is going to bring back.
pub(in crate::app) fn server_world_container(
    directory: &Path,
    config_file: impl Fn(&str) -> PathBuf,
) -> Option<PathBuf> {
    let config = get_runtime_config(directory).ok()?;
    let value = configured_container(&config, config_file)?;
    let container = without_dots(&directory.join(value));
    (container.is_absolute() && !is_same_folder(&container, directory)).then_some(container)
}

/// Fails when the world container can't be read, so worlds are never silently
/// left out of a backup or restored into a folder that isn't really there. A
/// container inside the server folder that doesn't exist yet is fine: it holds
/// nothing, and the server or a restore creates it.
pub(in crate::app) fn ensure_container_reachable(
    directory: &Path,
    container: &Path,
) -> Result<(), String> {
    let Err(err) = fs::read_dir(container) else {
        return Ok(());
    };
    // A link whose target is gone (an unplugged drive) is not a new folder.
    let is_broken_link = container
        .ancestors()
        .take_while(|path| *path != directory)
        .any(|path| path.symlink_metadata().is_ok() && !path.exists());
    if err.kind() == io::ErrorKind::NotFound && container.starts_with(directory) && !is_broken_link
    {
        return Ok(());
    }
    Err(format!(
        "mserve can't open this server's world folder ({}). Reconnect its drive or fix the world container setting, then try again.",
        container.display()
    ))
}

/// The level name a launch flag sets, which overrides `level-name` in
/// `server.properties`.
pub(in crate::app) fn launch_level_name(directory: &Path) -> Option<String> {
    let config = get_runtime_config(directory).ok()?;
    let provider = normalize_provider_name(config.provider_name()).unwrap_or_default();
    let spellings: &[&str] = if matches!(provider.as_str(), "paper" | "purpur" | "folia" | "spigot")
    {
        &["--world", "--level-name", "-w"]
    } else {
        &["--world"]
    };
    let flags = config.custom_flags.as_deref().unwrap_or_default();
    flag_value(flags, spellings).map(str::to_string)
}

/// The level the server loads: a launch flag, else `level-name` in the
/// server.properties in `properties_in` (the server folder, or a backup whose
/// copy a restore brings back), else `world`.
pub(in crate::app) fn level_name(directory: &Path, properties_in: &Path) -> String {
    launch_level_name(directory)
        .or_else(|| read_property(properties_in, "level-name"))
        .unwrap_or_else(|| "world".to_string())
}

mod subfolders;
pub(in crate::app) use subfolders::*;

/// Folders mserve or a backup scope owns. A world in a subfolder can't be in one:
/// a restore replaces or writes them as a whole.
const OWNED_FOLDERS: [&str; 6] = [
    "plugins",
    "mods",
    "config",
    "inactive",
    ".backups",
    "mserve-world-container",
];

/// Whether `path`, relative to the folder worlds are kept in, can hold a world in
/// a subfolder: two or more plain names, not starting in a folder mserve owns.
pub(in crate::app) fn is_nested_world_path(path: &Path) -> bool {
    let plain = path
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    let mut parts = path.components();
    let (Some(first), Some(_)) = (parts.next(), parts.next()) else {
        return false;
    };
    // Windows ignores trailing dots and spaces: `config.` is `config`.
    let first = first.as_os_str().to_string_lossy();
    let first = first.trim_end_matches(['.', ' ']);
    plain
        && !OWNED_FOLDERS
            .iter()
            .any(|owned| first.eq_ignore_ascii_case(owned))
}

/// The folders of a level whose name has subfolders (`maps/survival`), relative
/// to the folder worlds are kept in: the level, then the `_nether` and `_the_end`
/// folders Bukkit puts beside it (it names them `<level-name>_<dimension>`;
/// vanilla keeps the dimensions inside the level folder). Empty for a single
/// name, and for one that is absolute, uses `..` or lies in a folder mserve owns.
pub(in crate::app) fn nested_level_folders(level: &str) -> Vec<PathBuf> {
    let path = Path::new(level)
        .components()
        .filter(|part| *part != Component::CurDir)
        .collect::<PathBuf>();
    let Some(name) = path.file_name().filter(|_| is_nested_world_path(&path)) else {
        return vec![];
    };
    ["", "_nether", "_the_end"]
        .iter()
        .map(|dimension| {
            let mut folder = name.to_os_string();
            folder.push(dimension);
            path.with_file_name(folder)
        })
        .collect()
}

/// Whether two paths name the same folder, however they are spelled.
pub(in crate::app) fn is_same_folder(first: &Path, second: &Path) -> bool {
    without_dots(first) == without_dots(second)
        || dunce::canonicalize(first)
            .is_ok_and(|first| dunce::canonicalize(second).is_ok_and(|second| first == second))
}

/// `path` with `.` and `..` resolved lexically.
pub(in crate::app) fn without_dots(path: &Path) -> PathBuf {
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            other => resolved.push(other),
        }
    }
    resolved
}

/// The container as configured. Every server takes `--universe`; Bukkit adds
/// more spellings of it and a config setting, which the flag overrides.
fn configured_container(
    config: &RuntimeServerConfig,
    config_file: impl Fn(&str) -> PathBuf,
) -> Option<String> {
    let provider = normalize_provider_name(config.provider_name()).unwrap_or_default();
    let is_paper = matches!(provider.as_str(), "paper" | "purpur" | "folia");
    let is_spigot = provider == "spigot";

    let spellings: &[&str] = if is_paper || is_spigot {
        &["--universe", "--world-container", "--world-dir", "-W"]
    } else {
        &["--universe"]
    };
    let flags = config.custom_flags.as_deref().unwrap_or_default();
    if let Some(value) = flag_value(flags, spellings) {
        return Some(value.to_string());
    }

    let setting = |file: &str, section: &str| {
        let bytes = fs::read(config_file(file)).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        yaml_setting(&text, section, "world-container").map(str::to_string)
    };
    if is_paper {
        // Paper 26.4 merged bukkit.yml into paper-global.yml and ignores it since.
        setting("config/paper-global.yml", "misc").or_else(|| setting("bukkit.yml", "settings"))
    } else if is_spigot && is_older_than_1_16(config) {
        // Spigot stopped reading the setting in 1.16 (SPIGOT-5824); Paper fixed it.
        setting("bukkit.yml", "settings")
    } else {
        None
    }
}

/// False when the Minecraft version is unknown.
fn is_older_than_1_16(config: &RuntimeServerConfig) -> bool {
    let version = config
        .provider
        .as_ref()
        .map_or("", |provider| provider.minecraft_version.trim());
    let mut parts = version.split('.').map(str::parse::<u32>);
    matches!((parts.next(), parts.next()), (Some(Ok(1)), Some(Ok(minor))) if minor < 16)
}

/// The value of the first flag with one of these spellings, written as
/// `--name value`, `--name=value`, `-N value`, `-Nvalue` or `-N=value`.
fn flag_value<'a>(flags: &'a [String], spellings: &[&str]) -> Option<&'a str> {
    flags.iter().enumerate().find_map(|(index, flag)| {
        let (spelling, rest) = spellings
            .iter()
            .find_map(|spelling| Some((spelling, flag.strip_prefix(spelling)?)))?;
        if rest.is_empty() {
            return flags.get(index + 1).map(String::as_str);
        }
        rest.strip_prefix('=')
            .or_else(|| (!spelling.starts_with("--")).then_some(rest))
    })
}

/// The one-line value of `key` directly under the top-level `section`. Covers
/// the block style Bukkit and Paper write, which saves a YAML parser for this
/// one value.
fn yaml_setting<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    fn value_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
        line.strip_prefix(key)?.strip_prefix(':')
    }
    let indent = |line: &str| line.len() - line.trim_start().len();

    let mut lines = text
        .trim_start_matches('\u{feff}')
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !line.is_empty() && !line.starts_with('#')
        })
        .skip_while(|line| value_of(line, section).is_none())
        .skip(1)
        .take_while(|line| indent(line) > 0)
        .peekable();
    let column = indent(lines.peek()?);
    lines
        .filter(|line| indent(line) == column)
        .find_map(|line| value_of(line.trim_start(), key))
        .map(yaml_scalar)
}

/// `path` with `.` and `..` resolved lexically, or `None` when it is absolute
/// or climbs out of the folder it is relative to.
fn path_inside(path: &Path) -> Option<PathBuf> {
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => resolved.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if !resolved.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(resolved)
}
