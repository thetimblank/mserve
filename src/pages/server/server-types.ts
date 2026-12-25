import type { AutoBackupMode, BackupPolicy, BackupScopeItem, Server as MserveServer } from '@/data/servers';
import type { HostingChoice } from '@/lib/hosting-choice';
import type { Provider, RamMode } from '@/lib/mserve-schema';

export type ServerOutputEvent = {
	directory: string;
	stream: string;
	line: string;
};

// NOTE: the Rust `ScannedBackup` struct serializes camelCase.
export type ScannedBackupEntry = {
	directory: string;
	createdAt?: string;
	size?: number;
	name?: string | null;
	reason?: string | null;
	locked?: boolean;
	contents?: string[];
};

export type CreateServerBackupResult = {
	backup: ScannedBackupEntry;
	deletedBackupsCount: number;
};

/** Payload of the `server-backups-changed` event (an automatic backup finished). */
export type ServerBackupsChangedEvent = {
	directory: string;
	reason: 'on_start' | 'on_close' | 'interval' | 'scheduled';
	deletedBackupsCount: number;
	error: string | null;
};

export type RestoreServerBackupResult = {
	deletedBackupsCount: number;
	/** False when nothing the restore replaces held any data, so no safety snapshot was taken. */
	snapshotCreated: boolean;
	/**
	 * Worlds the restore left alone because their folder is outside the server folder and they
	 * may be another server's. `folder` is where the backup keeps them.
	 */
	skippedWorlds: { names: string[]; folder: string } | null;
};

export type ScanServerContentsResult = {
	plugins: MserveServer['plugins'];
	mods: MserveServer['mods'];
	worlds: MserveServer['worlds'];
	datapacks: MserveServer['datapacks'];
	backups: ScannedBackupEntry[];
	worldsSizeBytes: number;
	backupsSizeBytes: number;
	unbackedWorlds: NonNullable<MserveServer['unbackedWorlds']>;
};

/** Backend lifecycle states (mirrors the Rust `LifecycleState`, kebab-case). */
export type ServerRuntimeState =
	| 'offline'
	| 'starting'
	| 'online'
	| 'stopping'
	| 'crashed'
	| 'running-external'
	| 'sleeping';

/** A single live telemetry reading from the backend supervisor. */
export type TelemetrySample = {
	timestamp: number;
	online: boolean;
	/** Process down but the port is held in sleep mode. Excludes `online`. */
	sleeping: boolean;
	playersOnline: number | null;
	playersMax: number | null;
	serverVersion: string | null;
	providerVersion: string | null;
	tps: number | null;
	/** Process memory as a percent of `heapMaxGb`. */
	ramUsed: number | null;
	ramBytes: number | null;
	/** The max heap this run started with (auto RAM's live cap, or the manual heap). */
	heapMaxGb?: number | null;
	cpuUsed: number | null;
	uptime: string | null;
};

/** Payload of the `server-runtime-state` event. */
export type ServerRuntimeStateEvent = {
	directory: string;
	state: ServerRuntimeState;
	pid: number | null;
	startedAt: string | null;
	exitCode: number | null;
	stderrTail: string[];
	/** The actual port the server is bound to (authoritative over local config). */
	serverPort: number | null;
	/** The run is ending because it was asked to (stop, force kill, restart). */
	stopRequested: boolean;
};

/** Payload of the `server-telemetry` event. */
export type ServerTelemetryEvent = {
	directory: string;
	sample: TelemetrySample;
};

/** One-shot snapshot returned by the `get_server_runtime` command. */
export type ServerRuntimeSnapshot = {
	state: ServerRuntimeState;
	pid: number | null;
	startedAt: string | null;
	exitCode: number | null;
	stderrTail: string[];
	sample: TelemetrySample | null;
	/** The actual port the server is bound to (`null` when not tracked). */
	serverPort: number | null;
};

/** Details of the most recent unexpected server exit, shown in the crash panel. */
export type CrashInfo = {
	exitCode: number | null;
	stderrTail: string[];
	at: Date;
};

/** A bucket-averaged history point from the telemetry store (Statistics tab, dashboard). */
export type TelemetryHistoryPoint = {
	timestamp: number;
	online: boolean;
	/** Bucket classified as sleep mode (port held, process down). Excludes `online`. */
	sleeping: boolean;
	playersOnline: number | null;
	tps: number | null;
	ramBytes: number | null;
	ramUsed: number | null;
	cpuUsed: number | null;
};

export type UpdateServerSettingsPayload = {
	directory: string;
	ram: number;
	ram_mode: RamMode;
	storage_limit: number;
	auto_backup: AutoBackupMode[];
	auto_backup_interval: number;
	auto_restart: boolean;
	sleep_enabled: boolean;
	sleep_idle_minutes: number;
	sleep_motd: string;
	custom_flags: string[];
	java_installation?: string;
	provider: Provider;
	telemetry_host?: string;
	telemetry_port?: number;
	jar_swap_path?: string;
	new_directory?: string;
	backup_policy?: BackupPolicy;
	backup_max_count?: number;
	backup_max_age_days?: number;
	backup_scope?: BackupScopeItem[];
};

/** Result of `update_server_settings` (the Rust struct serializes camelCase). */
export type UpdateServerSettingsResult = {
	directory: string;
	file: string;
	provider: Provider;
	telemetryHost: string;
	telemetryPort: number;
	/** The server's JVM was running: the changes apply on its next start, and the fields above are the saved ones. */
	staged: boolean;
};

/** Per-server tunnel status (mirrors the Rust `ServerTunnelInfo.status` strings,
 * plus the transient `starting`/`error` states pushed via `playit-tunnel-state`). */
export type TunnelStatus = 'online' | 'offline' | 'starting' | 'error' | 'disabled';

/** One-shot snapshot returned by the `get_server_tunnel` command. */
export type ServerTunnelInfo = {
	enabled: boolean;
	address: string | null;
	status: TunnelStatus;
	/** mserve.json `hosting_choice` (`null` for a server without one). */
	hostingChoice: HostingChoice | null;
};

/** Payload of the `playit-tunnel-state` event. */
export type PlayitTunnelStateEvent = {
	directory: string;
	status: TunnelStatus;
	address: string | null;
	error: string | null;
	/** Progress text while starting (playit's own status for a tunnel it is still setting up). */
	message: string | null;
};

/** Per-server UPnP router-forward status (mirrors the Rust `ServerUpnpInfo.status`
 * strings and the `server-upnp-state` event). */
export type UpnpStatus = 'active' | 'starting' | 'error' | 'off' | 'disabled';

/** One-shot snapshot returned by the `get_server_upnp` command. */
export type ServerUpnpInfo = {
	enabled: boolean;
	status: UpnpStatus;
	/** Public `ip:port` while the forward is active. */
	address: string | null;
	error: string | null;
};

/** Payload of the `server-upnp-state` event. */
export type ServerUpnpStateEvent = {
	directory: string;
	status: Exclude<UpnpStatus, 'disabled'>;
	address: string | null;
	error: string | null;
};

/** Payload of the `playit-claim-state` event. */
export type PlayitClaimStateEvent = {
	status: 'pending' | 'claimed' | 'error';
	claimUrl: string | null;
	error: string | null;
};

export type ServerContentTab =
	| 'overview'
	| 'network'
	| 'statistics'
	| 'toybox'
	| 'plugins'
	| 'mods'
	| 'worlds'
	| 'datapacks'
	| 'backups'
	| 'settings';

export type ServerSettingsForm = {
	ram: number;
	ram_mode: RamMode;
	storage_limit: number;
	auto_backup: AutoBackupMode[];
	auto_backup_interval: number;
	auto_restart: boolean;
	sleep_enabled: boolean;
	sleep_idle_minutes: number;
	sleep_motd: string;
	custom_flags: string[];
	java_installation: string;
	provider: Provider;
	telemetry_host: string;
	telemetry_port: number;
	jar_swap_path: string;
	new_directory: string;
};
