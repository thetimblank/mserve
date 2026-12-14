import {
	DEFAULT_AUTO_BACKUP_INTERVAL_MINUTES,
	DEFAULT_RAM_GB,
	DEFAULT_SLEEP_IDLE_MINUTES,
	DEFAULT_SLEEP_MOTD,
	DEFAULT_STORAGE_LIMIT_GB,
	TELEMETRY_POLLING,
} from './mserve-consts';

export type AutoBackupMode = 'interval' | 'on_close' | 'on_start';
/**
 * How the heap is sized:
 * - `auto` — mserve picks the max heap at each start from the server type, its
 *   plugins/mods and player slots, capped by free system memory; `ram` is only
 *   kept as the manual fallback.
 * - `manual` — `ram` is the fixed heap (`-Xms` = `-Xmx`).
 */
export type RamMode = 'auto' | 'manual';

/** Anything but `auto` reads as `manual` (files from before auto RAM have no key). */
export const normalizeRamMode = (raw: unknown): RamMode => (raw === 'auto' ? 'auto' : 'manual');
/**
 * How old backups are cleaned up:
 * - `smart` — keeps everything recent, then thins to one per day, week, month.
 * - `simple` — only the explicit caps (count / age / storage) apply.
 */
export type BackupPolicy = 'smart' | 'simple';
/** What a backup snapshot captures. */
export type BackupScopeItem = 'worlds' | 'plugins' | 'mods' | 'configs';

const BACKUP_SCOPE_ITEMS: BackupScopeItem[] = ['worlds', 'plugins', 'mods', 'configs'];

export const normalizeBackupPolicy = (raw: unknown): BackupPolicy =>
	raw === 'simple' ? 'simple' : 'smart';

/** Keeps only known scope items (canonical order); empty falls back to worlds. */
export const normalizeBackupScope = (raw: unknown): BackupScopeItem[] => {
	if (!Array.isArray(raw)) return ['worlds'];
	const items = BACKUP_SCOPE_ITEMS.filter((item) => raw.includes(item));
	return items.length > 0 ? items : ['worlds'];
};
export type ProviderName =
	| 'paper'
	| 'folia'
	| 'purpur'
	| 'spigot'
	| 'vanilla'
	| 'velocity'
	| 'bungeecord'
	| 'fabric'
	| 'forge'
	| 'neoforge';
export type TelemetryKey = (typeof TELEMETRY_POLLING)[number];
export type TelemetryPolling = TelemetryKey[];
export type ProviderKind = 'plugin' | 'vanilla' | 'proxy' | 'modded' | 'unknown';
export type ProviderTab = 'plugin' | 'vanilla' | 'proxies' | 'modded';

/**
 * The provider data that lives in `mserve.json` — version-specific, per-server
 * state. Descriptive, version-independent metadata (kind, tab, command support,
 * channel labels) is NOT stored here; look it up from the catalog via
 * {@link file://./server-provider.ts}'s `getProviderDescriptor(name)`.
 */
export interface Provider {
	name: ProviderName;
	file: string;
	download_url?: string;
	provider_version: string;
	minecraft_version: string;
	/**
	 * @example 21 = 'JDK v21'
	 */
	jdk_versions: number[];
	supported_telemetry: TelemetryPolling;
	stable: boolean;
}

export const createDefaultProviderChecks = (): TelemetryPolling => [...TELEMETRY_POLLING];

export type MserveJsonProps = {
	id: string;
	file: string;
	ram: number;
	ram_mode: RamMode;
	storage_limit: number;
	auto_backup: AutoBackupMode[];
	auto_backup_interval: number;
	backup_policy: BackupPolicy;
	/** Maximum number of backups to keep. 0 = no count cap. */
	backup_max_count: number;
	/** Delete backups older than this many days. 0 = no age cap. */
	backup_max_age_days: number;
	backup_scope: BackupScopeItem[];
	auto_restart: boolean;
	/** Sleep mode: stop + hold the port after `sleep_idle_minutes` of no players. */
	sleep_enabled: boolean;
	sleep_idle_minutes: number;
	/** MOTD shown in the server list while sleeping (legacy-§ color codes). */
	sleep_motd: string;
	custom_flags: string[];
	created_at: string;
	java_installation: string | undefined;
	provider: Provider;
	telemetry_host: string;
	telemetry_port: number;
};

export type MserveStats = {
	online: boolean;
	players_online: number | null;
	players_max: number | null;
	server_version: string | null;
	provider_version: string | null;
	tps: number | null;
	ram_used: number | null;
	/** The running server's max heap in GB (auto RAM's live cap); `null` while stopped. */
	heap_max_gb?: number | null;
	cpu_used: number | null;
	uptime: Date | null;
	worlds_size_bytes: number;
	backups_size_bytes: number;
};

export type MserveJsonFormProps = {
	directory: string;
	create_directory_if_missing: boolean;
	file: string;
	ram: number;
	ram_mode: RamMode;
	storage_limit: number;
	auto_restart: boolean;
	sleep_enabled: boolean;
	sleep_idle_minutes: number;
	sleep_motd: string;
	auto_backup: AutoBackupMode[];
	auto_backup_interval: number;
	auto_agree_eula: boolean;
	java_installation: string;
	provider: Provider | null;
};

export type MserveRepairPayload = Pick<
	MserveJsonFormProps,
	| 'directory'
	| 'file'
	| 'ram'
	| 'ram_mode'
	| 'storage_limit'
	| 'auto_restart'
	| 'auto_backup'
	| 'auto_backup_interval'
	| 'java_installation'
> & {
	/** The id the app knows the server by; a rebuild keeps it (else the old file's, else a new one). */
	id?: string;
	create_directory_if_missing?: boolean;
	auto_agree_eula?: boolean;
	// Sleep-mode fields are optional here; the backend keeps the existing
	// mserve.json values (or the defaults) when they're omitted.
	sleep_enabled?: boolean;
	sleep_idle_minutes?: number;
	sleep_motd?: string;
	custom_flags: string[];
	provider: Provider;
	telemetry_host?: string;
	telemetry_port?: number;
};

export const createDefaultMserveForm = (): MserveJsonFormProps => ({
	directory: '',
	create_directory_if_missing: true,
	file: '',
	ram: DEFAULT_RAM_GB,
	ram_mode: 'auto',
	storage_limit: DEFAULT_STORAGE_LIMIT_GB,
	auto_restart: false,
	sleep_enabled: false,
	sleep_idle_minutes: DEFAULT_SLEEP_IDLE_MINUTES,
	sleep_motd: DEFAULT_SLEEP_MOTD,
	auto_backup: ['on_close'],
	auto_backup_interval: DEFAULT_AUTO_BACKUP_INTERVAL_MINUTES,
	auto_agree_eula: true,
	java_installation: '',
	provider: null,
});
