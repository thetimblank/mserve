//! Characterization tests for `commands/runtime.rs`: they pin the launch
//! command builder, the port/reservation bookkeeping and the stop helpers as
//! they behave today, so a later change can't silently alter them.
//!
//! Not covered: every function that takes a `tauri::AppHandle` (start, stop,
//! sleep, restart, force kill, delete, external adoption). They need the
//! concrete Wry runtime and a real JVM; see the e2e matrix for those paths.

mod heap;
mod jvm_args;
mod launch_args;
mod lifecycle;
mod ports;

use super::*;
use crate::app::LifecycleState;
use crate::app::MserveProvider;
use crate::app::commands::runtime::launch_args::resolve_server_start_args;
use crate::app::support::ALL_INTERFACES;
use crate::app::support::ServerKind;
use std::fs;
use std::net::IpAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

fn provider(name: &str) -> MserveProvider {
    MserveProvider {
        name: name.to_string(),
        file: "server.jar".to_string(),
        download_url: None,
        provider_version: "  123  ".to_string(),
        minecraft_version: "1.21.4".to_string(),
        jdk_versions: vec![21],
        supported_telemetry: vec![],
        stable: true,
    }
}

fn manual_config() -> RuntimeServerConfig {
    RuntimeServerConfig {
        file: "server.jar".to_string(),
        ram: Some(2.0),
        ram_mode: Some("manual".to_string()),
        ..Default::default()
    }
}

fn args_of(directory: &Path, config: &RuntimeServerConfig) -> Vec<String> {
    let (heap, _) = resolve_heap(config, None, &HashMap::new(), "k");
    resolve_server_start_args(directory, config, &heap)
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

fn runtime_with(
    key: &str,
    host: &str,
    port: u16,
    state: LifecycleState,
) -> (String, ServerRuntime) {
    let mut runtime = new_runtime(
        format!("C:/servers/{key}"),
        key,
        &manual_config(),
        host.to_string(),
        port,
        1,
        state,
    );
    runtime.listen_ip = host.parse().unwrap_or(ALL_INTERFACES);
    (key.to_string(), runtime)
}

fn ip(value: &str) -> IpAddr {
    value.parse().unwrap()
}

const ARGS_FILE: &str = if cfg!(windows) {
    "win_args.txt"
} else {
    "unix_args.txt"
};

fn write_args_file(directory: &Path, vendor: &[&str], version: &str) -> PathBuf {
    let mut relative = PathBuf::from("libraries");
    for part in vendor {
        relative.push(part);
    }
    relative.push(version);
    relative.push(ARGS_FILE);
    let absolute = directory.join(&relative);
    fs::create_dir_all(absolute.parent().unwrap()).unwrap();
    fs::write(&absolute, "-cp x").unwrap();
    relative
}

const FORGE: &[&str] = &["net", "minecraftforge", "forge"];
const NEOFORGE: &[&str] = &["net", "neoforged", "neoforge"];
