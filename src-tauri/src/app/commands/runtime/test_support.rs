//! Runtime fixtures the launch and lifecycle tests share.

use super::*;
use crate::app::{LifecycleState, RuntimeServerConfig, ServerRuntime};

pub(super) fn config(ram_mode: Option<&str>) -> RuntimeServerConfig {
    RuntimeServerConfig {
        file: "paper.jar".to_string(),
        ram: Some(4.0),
        ram_mode: ram_mode.map(str::to_string),
        custom_flags: Some(vec!["--nogui".to_string()]),
        ..Default::default()
    }
}

/// A child that has already exited, with its status collected by `wait`
/// the way a start's `try_wait` would collect it.
fn exited_child() -> std::process::Child {
    #[cfg(windows)]
    let mut command = std::process::Command::new("cmd");
    #[cfg(windows)]
    command.args(["/C", "exit 0"]);
    #[cfg(not(windows))]
    let mut command = std::process::Command::new("sh");
    #[cfg(not(windows))]
    command.args(["-c", "exit 0"]);
    let mut child = command.spawn().expect("spawn a short-lived process");
    child.wait().expect("wait for it to exit");
    child
}

/// An online, mserve-owned runtime whose JVM has exited unreaped.
pub(super) fn runtime_with_exited_child() -> ServerRuntime {
    let mut runtime = new_runtime(
        "C:/servers/a".to_string(),
        "a",
        &config(Some("manual")),
        "127.0.0.1".to_string(),
        25565,
        1,
        LifecycleState::Online,
    );
    runtime.java_executable = Some("java".to_string());
    let child = exited_child();
    runtime.pid = Some(child.id());
    runtime.child = Some(child);
    runtime
}
