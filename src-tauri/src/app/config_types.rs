//! mserve.json as the app reads, writes and exchanges it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub(super) struct MserveProvider {
    pub(super) name: String,
    pub(super) file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) download_url: Option<String>,
    pub(super) provider_version: String,
    pub(super) minecraft_version: String,
    pub(super) jdk_versions: Vec<u32>,
    pub(super) supported_telemetry: Vec<String>,
    pub(super) stable: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct InitServerPayload {
    pub(super) directory: String,
    pub(super) create_directory_if_missing: bool,
    /// True when the directory was pre-populated (modpack or loader install): the
    /// jar is already in place and existing content (e.g. an overrides-provided
    /// server.properties) is expected rather than a conflict.
    #[serde(default)]
    pub(super) adopt_existing_directory: bool,
    pub(super) file: String,
    pub(super) ram: f64,
    /// "auto" | "manual". Missing means "auto": new servers size themselves.
    #[serde(default)]
    pub(super) ram_mode: Option<String>,
    pub(super) storage_limit: u32,
    pub(super) auto_restart: bool,
    #[serde(default)]
    pub(super) sleep_enabled: bool,
    #[serde(default)]
    pub(super) sleep_idle_minutes: Option<u32>,
    #[serde(default)]
    pub(super) sleep_motd: Option<String>,
    pub(super) auto_backup: Vec<String>,
    pub(super) auto_backup_interval: u32,
    pub(super) auto_agree_eula: bool,
    pub(super) java_installation: Option<String>,
    #[serde(default)]
    pub(super) custom_flags: Option<Vec<String>>,
    pub(super) provider: Option<MserveProvider>,
    /// The wizard's "How will others connect?" answer: "tunnel" |
    /// "port-forward" | "local". Missing (or unknown) stores none.
    #[serde(default)]
    pub(super) hosting_choice: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct InitServerResult {
    pub(super) ok: bool,
    pub(super) message: String,
    pub(super) id: String,
    pub(super) file: String,
    pub(super) directory: String,
    /// The port saved to the new server's mserve.json. Only set by
    /// `initialize_server`: an import takes it from the sync that follows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) telemetry_port: Option<u16>,
    /// What an import changed that the user should hear about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) notice: Option<String>,
}

/// A server the app already lists, so `import_server` can tell a copied folder.
#[derive(Debug, Deserialize)]
pub(super) struct ListedServer {
    pub(super) id: String,
    pub(super) directory: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct RepairMserveJsonPayload {
    /// The id the app already knows the server by. A rebuild keeps it so network
    /// membership, routes and update checks still resolve. `None` falls back to
    /// the existing file's id, then a fresh one.
    #[serde(default)]
    pub(super) id: Option<String>,
    pub(super) directory: String,
    pub(super) file: String,
    pub(super) ram: f64,
    /// `None` keeps the value from the existing mserve.json (if any).
    #[serde(default)]
    pub(super) ram_mode: Option<String>,
    pub(super) storage_limit: u32,
    pub(super) auto_backup: Vec<String>,
    pub(super) auto_backup_interval: u32,
    pub(super) auto_restart: bool,
    /// `None` keeps the value from the existing mserve.json (if any).
    #[serde(default)]
    pub(super) sleep_enabled: Option<bool>,
    #[serde(default)]
    pub(super) sleep_idle_minutes: Option<u32>,
    #[serde(default)]
    pub(super) sleep_motd: Option<String>,
    pub(super) custom_flags: Vec<String>,
    pub(super) java_installation: Option<String>,
    pub(super) provider: Option<MserveProvider>,
    pub(super) telemetry_host: Option<String>,
    pub(super) telemetry_port: Option<u16>,
}

#[derive(Debug, Serialize, Clone)]
pub(super) struct SyncedMserveConfig {
    pub(super) id: String,
    pub(super) file: String,
    pub(super) ram: f64,
    /// "auto": mserve picks the heap at each start (see `support/auto_ram.rs`)
    /// and `ram` is only the manual fallback. "manual": `ram` is the fixed heap.
    pub(super) ram_mode: String,
    pub(super) storage_limit: u32,
    pub(super) auto_backup: Vec<String>,
    pub(super) auto_backup_interval: u32,
    /// Retention policy: "smart" (thin old backups: dailies → weeklies →
    /// monthlies) or "simple" (only the explicit caps below apply).
    pub(super) backup_policy: String,
    /// Maximum number of backups to keep. 0 = no count cap.
    pub(super) backup_max_count: u32,
    /// Delete backups older than this many days. 0 = no age cap.
    pub(super) backup_max_age_days: u32,
    /// What a backup contains: any of "worlds", "plugins", "mods", "configs".
    pub(super) backup_scope: Vec<String>,
    pub(super) auto_restart: bool,
    /// Sleep mode: park the server and hold its port with a wake listener after
    /// `sleep_idle_minutes` with no players; a join attempt boots it back up.
    pub(super) sleep_enabled: bool,
    pub(super) sleep_idle_minutes: u32,
    /// MOTD shown in the server list while sleeping (legacy-§ color codes).
    pub(super) sleep_motd: String,
    pub(super) custom_flags: Vec<String>,
    pub(super) java_installation: Option<String>,
    pub(super) provider: MserveProvider,
    pub(super) telemetry_host: String,
    pub(super) telemetry_port: u16,
    pub(super) created_at: String,
    /// Whether public tunneling (playit.gg) is enabled for this server.
    pub(super) tunnel_enabled: bool,
    /// The provisioned playit tunnel id, once created (for reuse across starts).
    pub(super) tunnel_id: Option<String>,
    /// Last-known public tunnel address, surfaced even while offline.
    pub(super) tunnel_address: Option<String>,
    /// Whether mserve asks the router (UPnP) to forward the port while running.
    pub(super) upnp_enabled: bool,
    /// Whether mserve provisions RCON on start and uses it (TPS, the players
    /// panel, reaching a server it didn't start). Off: mserve never connects and
    /// leaves the RCON keys in server.properties to the user.
    pub(super) rcon_enabled: bool,
    /// How the user said others will connect: "tunnel" | "port-forward" |
    /// "local", set by the wizard and moved by later tunnel/UPnP toggles. `None`
    /// for servers mserve didn't create (see `support/mserve_config/hosting_choice.rs`).
    pub(super) hosting_choice: Option<String>,
    /// What the players panel does when a player who isn't whitelisted tries
    /// to join: "until-handled" | "auto-hide" | "off" (see
    /// `support/mserve_config/whitelist_join_prompt.rs`). Saved live, never staged.
    pub(super) whitelist_join_prompt: String,
}

#[derive(Debug, Serialize)]
pub(super) struct SyncMserveJsonResult {
    pub(super) status: String,
    pub(super) message: String,
    pub(super) config: Option<SyncedMserveConfig>,
    pub(super) updated: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct UpdateServerSettingsPayload {
    pub(super) directory: String,
    pub(super) ram: f64,
    /// `None` keeps the value already in mserve.json.
    #[serde(default)]
    pub(super) ram_mode: Option<String>,
    pub(super) storage_limit: u32,
    pub(super) auto_backup: Vec<String>,
    pub(super) auto_backup_interval: u32,
    pub(super) auto_restart: bool,
    #[serde(default)]
    pub(super) sleep_enabled: bool,
    #[serde(default)]
    pub(super) sleep_idle_minutes: Option<u32>,
    #[serde(default)]
    pub(super) sleep_motd: Option<String>,
    pub(super) custom_flags: Vec<String>,
    pub(super) java_installation: Option<String>,
    pub(super) provider: MserveProvider,
    pub(super) telemetry_host: Option<String>,
    pub(super) telemetry_port: Option<u16>,
    pub(super) jar_swap_path: Option<String>,
    pub(super) new_directory: Option<String>,
    // Backup retention/scope settings. Optional so older callers that don't
    // send them keep the values already in mserve.json.
    pub(super) backup_policy: Option<String>,
    pub(super) backup_max_count: Option<u32>,
    pub(super) backup_max_age_days: Option<u32>,
    pub(super) backup_scope: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UpdateServerSettingsResult {
    pub(super) directory: String,
    pub(super) file: String,
    pub(super) provider: MserveProvider,
    pub(super) telemetry_host: String,
    pub(super) telemetry_port: u16,
    /// The JVM was running, so the changes were staged for its next start and
    /// the fields above are still the saved ones.
    pub(super) staged: bool,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub(super) struct RuntimeServerConfig {
    pub(super) id: Option<String>,
    pub(super) file: String,
    pub(super) ram: Option<f64>,
    pub(super) ram_mode: Option<String>,
    pub(super) storage_limit: Option<u32>,
    pub(super) custom_flags: Option<Vec<String>>,
    pub(super) java_installation: Option<String>,
    pub(super) provider: Option<MserveProvider>,
    pub(super) telemetry_host: Option<String>,
    pub(super) telemetry_port: Option<u16>,
    #[serde(default)]
    pub(super) tunnel_enabled: bool,
    #[serde(default)]
    pub(super) tunnel_id: Option<String>,
    #[serde(default)]
    pub(super) tunnel_address: Option<String>,
    #[serde(default)]
    pub(super) upnp_enabled: bool,
    pub(super) backup_policy: Option<String>,
    pub(super) backup_max_count: Option<u32>,
    pub(super) backup_max_age_days: Option<u32>,
    pub(super) backup_scope: Option<Vec<String>>,
    pub(super) auto_backup: Option<Vec<String>>,
    pub(super) auto_backup_interval: Option<u32>,
    #[serde(default)]
    pub(super) auto_restart: bool,
    #[serde(default)]
    pub(super) sleep_enabled: bool,
    pub(super) sleep_idle_minutes: Option<u32>,
    pub(super) sleep_motd: Option<String>,
    /// Read through `rcon_enabled()`: a missing key means on.
    pub(super) rcon_enabled: Option<bool>,
    pub(super) hosting_choice: Option<String>,
    /// Seamless wake (`support/wake_relay.rs`): mserve holds the port for the
    /// whole run and holds a join while the server wakes. Off when missing. Set
    /// by `set_server_seamless_wake`; the synced config leaves the key alone
    /// (it is kept as written, like any key it doesn't list).
    #[serde(default)]
    pub(super) seamless_wake: bool,
}

impl RuntimeServerConfig {
    /// Empty when mserve.json has no provider.
    pub(super) fn provider_name(&self) -> &str {
        self.provider
            .as_ref()
            .map_or("", |provider| provider.name.as_str())
    }

    /// Whether mserve manages RCON for this server (mserve.json `rcon_enabled`,
    /// on unless the user turned it off).
    pub(super) fn rcon_enabled(&self) -> bool {
        self.rcon_enabled.unwrap_or(true)
    }
}
