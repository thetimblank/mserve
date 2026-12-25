import type { Server } from '@/data/servers';
import type { InitServerResult, ServerSetupFormData, SyncedMserveConfig } from '@/lib/mserve-sync';
import {
	DEFAULT_AUTO_BACKUP_INTERVAL_MINUTES,
	DEFAULT_SERVER_PROVIDER,
	DEFAULT_SLEEP_IDLE_MINUTES,
	DEFAULT_STORAGE_LIMIT_GB,
	DEFAULT_TELEMETRY_HOST,
	DEFAULT_TELEMETRY_PORT,
} from '@/lib/mserve-consts';
import { normalizeRamMode } from '@/lib/mserve-schema';
import { normalizeWhitelistJoinPrompt } from '@/lib/join-prompts';
import { createProvider, isProxyProvider } from '@/lib/server-provider';

export const getServerNameFromDirectory = (directory: string) => {
	const segments = directory.split(/[\\/]/).filter(Boolean);
	return segments[segments.length - 1] || 'Server';
};

const buildServerShell = (
	directory: string,
): Omit<
	Server,
	| 'id'
	| 'file'
	| 'ram'
	| 'ram_mode'
	| 'storage_limit'
	| 'auto_backup'
	| 'auto_backup_interval'
	| 'backup_policy'
	| 'backup_max_count'
	| 'backup_max_age_days'
	| 'backup_scope'
	| 'auto_restart'
	| 'sleep_enabled'
	| 'sleep_idle_minutes'
	| 'sleep_motd'
	| 'java_installation'
	| 'custom_flags'
	| 'provider'
	| 'telemetry_host'
	| 'telemetry_port'
	| 'created_at'
> => ({
	name: getServerNameFromDirectory(directory),
	directory,
	status: 'offline',
	backups: [],
	datapacks: [],
	worlds: [],
	plugins: [],
	mods: [],
	stats: {
		online: false,
		players_online: null,
		players_max: null,
		server_version: null,
		provider_version: null,
		tps: null,
		ram_used: null,
		cpu_used: null,
		uptime: null,
		worlds_size_bytes: 0,
		backups_size_bytes: 0,
	},
});

// These build the Server shown immediately after create/import. A created one is
// optimistic: its authoritative, sanitized values land on the next launch, via the
// disk-sync effect in `data/servers.tsx` (which reads the Rust-written mserve.json).
// `buildCreatedServer` shapes the raw create form (the only frontend entry point
// not already backend-sanitized), so it keeps light guards; `buildImportedServer`
// copies its already-sanitized config straight through.

/** The fields of the IPC result needed to build a Server. */
type InitServerIdentity = Pick<InitServerResult, 'id' | 'file' | 'directory' | 'telemetryPort'>;

export const buildCreatedServer = (form: ServerSetupFormData, result: InitServerIdentity): Server => ({
	...buildServerShell(result.directory),
	id: result.id,
	file: result.file,
	ram: Math.max(1, Number(form.ram) || 1),
	ram_mode: form.ram_mode,
	storage_limit: Math.max(1, Number(form.storage_limit) || DEFAULT_STORAGE_LIMIT_GB),
	auto_backup: form.auto_backup,
	auto_backup_interval: Math.max(1, Number(form.auto_backup_interval) || DEFAULT_AUTO_BACKUP_INTERVAL_MINUTES),
	// New servers start on the smart retention policy; the backend writes the
	// same defaults into mserve.json.
	backup_policy: 'smart',
	backup_max_count: 0,
	backup_max_age_days: 0,
	backup_scope: ['worlds'],
	auto_restart: form.auto_restart,
	sleep_enabled: form.sleep_enabled,
	sleep_idle_minutes: Math.max(1, Number(form.sleep_idle_minutes) || DEFAULT_SLEEP_IDLE_MINUTES),
	sleep_motd: form.sleep_motd,
	java_installation: form.java_installation.trim() || undefined,
	custom_flags: isProxyProvider(form.provider) ? [] : ['--nogui'],
	provider: createProvider(form.provider ?? DEFAULT_SERVER_PROVIDER, { file: result.file }),
	telemetry_host: DEFAULT_TELEMETRY_HOST,
	// A proxy's default isn't 25565, and a settings save writes this value back.
	telemetry_port: result.telemetryPort ?? DEFAULT_TELEMETRY_PORT,
	created_at: new Date().toISOString(),
});

/**
 * The server fields mserve.json owns, from an already-sanitized synced config.
 * Not the id: a copied or restored file can hold another one, and adopting it
 * would orphan the server's network membership and routes.
 */
export const mapSyncedConfigToServer = (config: SyncedMserveConfig) => ({
	file: config.file,
	ram: config.ram,
	ram_mode: normalizeRamMode(config.ram_mode),
	storage_limit: config.storage_limit,
	auto_backup: config.auto_backup,
	auto_backup_interval: config.auto_backup_interval,
	backup_policy: config.backup_policy,
	backup_max_count: config.backup_max_count,
	backup_max_age_days: config.backup_max_age_days,
	backup_scope: config.backup_scope,
	auto_restart: config.auto_restart,
	sleep_enabled: config.sleep_enabled,
	sleep_idle_minutes: config.sleep_idle_minutes,
	sleep_motd: config.sleep_motd,
	java_installation: config.java_installation ?? undefined,
	custom_flags: config.custom_flags,
	provider: createProvider(config.provider, { file: config.file }),
	telemetry_host: config.telemetry_host,
	telemetry_port: config.telemetry_port,
	created_at: config.created_at,
	whitelist_join_prompt: normalizeWhitelistJoinPrompt(config.whitelist_join_prompt),
});

export const buildImportedServer = (result: InitServerIdentity, config: SyncedMserveConfig): Server => ({
	...buildServerShell(result.directory),
	...mapSyncedConfigToServer(config),
	id: config.id,
});
