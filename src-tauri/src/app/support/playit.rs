//! playit.gg tunneling subsystem.
//!
//! Lets a server be reached over the public internet with no router/firewall
//! config, via playit.gg's free persistent address. Everything runs in-process:
//!
//!   * **Account** — a single global playit "self-managed agent" secret is stored
//!     once in the app local data dir (`playit/secret.key`). Claiming is a pure REST
//!     flow (generate a code → user approves at a claim URL → exchange for the
//!     secret), driven with the official `playit-api-client`.
//!   * **Tunnels** — per server. We find-or-create a `minecraft-java` TCP tunnel
//!     (REST) whose origin points at the server's loopback port, and surface its
//!     persistent `display_address` (from the v1 run data, the same source the
//!     official agent reads) as the public address. A new tunnel sits in playit's
//!     `pending` list for a while; its status text is streamed to the UI.
//!   * **Agent** — per server we run `playit_agent_core::PlayitAgent` on Tauri's
//!     async runtime. An `OriginLookup` maps the tunnel to `127.0.0.1:<port>`.
//!     Its `CancellationToken` is the stop handle: cancel it and the run loop
//!     unwinds. Lifecycle is tied to the Minecraft process — the
//!     supervisor / stop paths cancel the agent when the server goes down.
//!
//! NOTE: one agent connection per tunneled server, all sharing the global secret.
//! This is the clean per-server fit; if playit ever rejects concurrent agent
//! connections under one secret, the fallback is a single shared agent whose
//! `OriginLookup` holds every active tunnel — localized to this module.

mod claim;
mod secret;
mod tunnel;

use serde::Serialize;
use tauri::Emitter;

pub(in crate::app) use claim::*;
pub(in crate::app) use secret::*;
pub(in crate::app) use tunnel::*;

const API_BASE: &str = "https://api.playit.gg";
/// Version string reported to `claim_setup`. playit gates tunnel creation on a
/// minimum agent version and parses this as `"<name> <semver>"` (the official CLI
/// sends `format!("playit {}", <playit release version>)`). This must be
/// playit's **release version**: the crates.io numbering (`0.20.1`) is below the
/// minimum and makes playit reject tunnel creation with `AgentVersionTooOld`. Keep
/// it in step with the playit release tag pinned in Cargo.toml
/// (https://github.com/playit-cloud/playit-agent/releases).
const AGENT_VERSION: &str = "playit 1.0.10";

const CLAIM_STATE_EVENT: &str = "playit-claim-state";
const TUNNEL_STATE_EVENT: &str = "playit-tunnel-state";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayitClaimStateEvent {
    /// "pending" | "claimed" | "error"
    status: String,
    claim_url: Option<String>,
    error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayitTunnelStateEvent {
    directory: String,
    /// "starting" | "online" | "error" | "offline"
    status: String,
    address: Option<String>,
    error: Option<String>,
    /// Progress text while starting (playit's own status for a pending tunnel).
    message: Option<String>,
}

fn emit_claim(
    app: &tauri::AppHandle,
    status: &str,
    claim_url: Option<String>,
    error: Option<String>,
) {
    let _ = app.emit(
        CLAIM_STATE_EVENT,
        PlayitClaimStateEvent {
            status: status.to_string(),
            claim_url,
            error,
        },
    );
}

/// Emits a `playit-tunnel-state` transition for a server.
pub(in crate::app) fn emit_tunnel_state(
    app: &tauri::AppHandle,
    directory: &str,
    status: &str,
    address: Option<String>,
    error: Option<String>,
) {
    emit_tunnel_progress(app, directory, status, address, error, None);
}

/// Emits a `playit-tunnel-state` transition carrying progress text.
pub(in crate::app) fn emit_tunnel_progress(
    app: &tauri::AppHandle,
    directory: &str,
    status: &str,
    address: Option<String>,
    error: Option<String>,
    message: Option<String>,
) {
    let _ = app.emit(
        TUNNEL_STATE_EVENT,
        PlayitTunnelStateEvent {
            directory: directory.to_string(),
            status: status.to_string(),
            address,
            error,
            message,
        },
    );
}
