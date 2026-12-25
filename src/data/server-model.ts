/** The server record, and how a stored or synced one is normalized and compared. */

import {
	type MserveJsonProps,
	type MserveStats,
	normalizeBackupPolicy,
	normalizeBackupScope,
	normalizeRamMode,
	type Provider,
} from '@/lib/mserve-schema';
import { createProvider } from '@/lib/server-provider';
import { toDate } from '@/lib/local-storage';
import {
	DEFAULT_SLEEP_IDLE_MINUTES,
	DEFAULT_SLEEP_MOTD,
	DEFAULT_TELEMETRY_HOST,
	DEFAULT_TELEMETRY_PORT,
} from '@/lib/mserve-consts';
import { normalizeWhitelistJoinPrompt, type WhitelistJoinPrompt } from '@/lib/join-prompts';
import { type ServerStatus } from './server-status';

/** A plugin, mod, datapack or world found in the server folder by the content scan. */
export type ServerContentItem = {
	name?: string;
	file: string;
	/** Catalog project page, for items installed from Modrinth. */
	url?: string;
	size?: number;
	activated: boolean;
	/** Catalog the item came from (`modrinth`), from the provenance sidecar. Unset = added by hand. */
	source?: string;
	/** When the item landed in the server folder (ms since the epoch). */
	addedAt?: number;
	/** Where the item is on disk, sent by the scan for worlds and datapacks (the server's config decides their folder). */
	path?: string;
	/** A world in a subfolder that backups leave out. */
	notBackedUp?: boolean;
};

/** Worlds in subfolders that a backup of the worlds leaves out. */
export type UnbackedWorlds = {
	/** Worlds, and folders ending in `/` that look like copies and hold some. */
	folders: string[];
	/** The search gave up early, so there may be more. */
	incomplete: boolean;
};

export interface Server extends MserveJsonProps {
	id: string;
	name: string;
	directory: string;
	status: ServerStatus;
	backups: {
		created_at: Date;
		directory: string;
		size?: number;
		/** User-given label for manual backups. */
		name?: string;
		/** "manual" | "on_start" | "on_close" | "interval" | "scheduled" | "pre_restore". */
		reason?: string;
		/** Locked backups are never removed by retention or storage limits. */
		locked?: boolean;
		/** Scope items captured in this backup ("worlds", "plugins", …). */
		contents?: string[];
	}[];
	datapacks: ServerContentItem[];
	worlds: Omit<ServerContentItem, 'url' | 'source'>[];
	plugins: ServerContentItem[];
	mods: ServerContentItem[];
	/** From the content scan, like the lists above. */
	unbackedWorlds?: UnbackedWorlds;
	stats: MserveStats;
	/**
	 * mserve.json `whitelist_join_prompt`: what the players panel does when a
	 * player who isn't whitelisted tries to join. Unset reads as `until-handled`.
	 */
	whitelist_join_prompt?: WhitelistJoinPrompt;
}

export type ServerUpdate = Partial<Omit<Server, 'stats'>> & { stats?: Partial<Server['stats']> };

const generateServerId = () => {
	if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
		return crypto.randomUUID();
	}

	return `server-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
};

const toIsoDateString = (value?: string | Date): string => toDate(value).toISOString();

export const sameStringList = (left?: string[], right?: string[]) => {
	const a = left ?? [];
	const b = right ?? [];
	if (a.length !== b.length) return false;
	return a.every((value, index) => value === b[index]);
};

const normalizeProvider = (provider: unknown, file: string): Provider => {
	if (provider && typeof provider === 'object' && typeof (provider as Partial<Provider>).name === 'string') {
		return createProvider(provider as Provider, { file });
	}

	return createProvider('vanilla', { file });
};

export const sameProvider = (left?: Provider, right?: Provider) => {
	if (!left || !right) return false;
	return JSON.stringify(left) === JSON.stringify(right);
};

const toNullableNumber = (value: unknown): number | null => {
	if (value == null) return null;
	const parsed = Number(value);
	if (!Number.isFinite(parsed)) return null;
	return Math.max(0, parsed);
};

const toNullableString = (value: unknown): string | null => {
	if (typeof value !== 'string') return null;
	const trimmed = value.trim();
	return trimmed.length > 0 ? trimmed : null;
};

export const normalizeTelemetryHost = (value?: string): string => {
	const trimmed = value?.trim();
	return trimmed && trimmed.length > 0 ? trimmed : DEFAULT_TELEMETRY_HOST;
};

export const normalizeTelemetryPort = (value?: number): number => {
	const parsed = Number(value);
	if (!Number.isInteger(parsed) || parsed < 1 || parsed > 65535) {
		return DEFAULT_TELEMETRY_PORT;
	}
	return parsed;
};

const sameDateValue = (left: Date | null, right: Date | null): boolean => {
	if (left === right) return true;
	if (!left || !right) return false;
	return left.getTime() === right.getTime();
};

export const sameStats = (left: MserveStats, right: MserveStats): boolean =>
	left.online === right.online &&
	left.players_online === right.players_online &&
	left.players_max === right.players_max &&
	left.server_version === right.server_version &&
	left.provider_version === right.provider_version &&
	left.tps === right.tps &&
	left.ram_used === right.ram_used &&
	(left.heap_max_gb ?? null) === (right.heap_max_gb ?? null) &&
	left.cpu_used === right.cpu_used &&
	sameDateValue(left.uptime, right.uptime) &&
	left.worlds_size_bytes === right.worlds_size_bytes &&
	left.backups_size_bytes === right.backups_size_bytes;

export const mergeStatsPatch = (current: MserveStats, patch: Partial<MserveStats>): MserveStats => ({
	online: typeof patch.online === 'boolean' ? patch.online : current.online,
	players_online:
		patch.players_online === undefined ? current.players_online : toNullableNumber(patch.players_online),
	players_max: patch.players_max === undefined ? current.players_max : toNullableNumber(patch.players_max),
	server_version:
		patch.server_version === undefined ? current.server_version : toNullableString(patch.server_version),
	provider_version:
		patch.provider_version === undefined
			? current.provider_version
			: toNullableString(patch.provider_version),
	tps: patch.tps === undefined ? current.tps : toNullableNumber(patch.tps),
	ram_used: patch.ram_used === undefined ? current.ram_used : toNullableNumber(patch.ram_used),
	heap_max_gb:
		patch.heap_max_gb === undefined ? (current.heap_max_gb ?? null) : toNullableNumber(patch.heap_max_gb),
	cpu_used: patch.cpu_used === undefined ? current.cpu_used : toNullableNumber(patch.cpu_used),
	uptime: patch.uptime === undefined ? current.uptime : patch.uptime ? toDate(patch.uptime) : null,
	worlds_size_bytes:
		patch.worlds_size_bytes === undefined
			? current.worlds_size_bytes
			: Math.max(0, Number(patch.worlds_size_bytes) || 0),
	backups_size_bytes:
		patch.backups_size_bytes === undefined
			? current.backups_size_bytes
			: Math.max(0, Number(patch.backups_size_bytes) || 0),
});

const toUniqueToggleFileList = <T extends { name?: string; file: string; activated: boolean }>(
	items?: T[],
) => {
	const seen = new Set<string>();
	const normalized: T[] = [];

	for (const item of items ?? []) {
		const file = item.file?.trim();
		if (!file) continue;
		const key = file.toLowerCase();
		if (seen.has(key)) continue;
		seen.add(key);
		normalized.push({
			...item,
			name: item.name?.trim() || undefined,
			file,
			activated: item.activated ?? true,
		});
	}

	return normalized;
};

const toUniqueBackups = (items?: Server['backups']) => {
	const seen = new Set<string>();
	const normalized: Server['backups'] = [];

	for (const item of items ?? []) {
		const directory = item.directory?.trim();
		if (!directory) continue;
		const key = directory.toLowerCase();
		if (seen.has(key)) continue;
		seen.add(key);
		normalized.push({
			directory,
			created_at: toDate(item.created_at),
			size: Math.max(0, Number(item.size) || 0),
			name: item.name?.trim() || undefined,
			reason: item.reason?.trim() || undefined,
			locked: item.locked === true,
			contents: Array.isArray(item.contents) ? item.contents : undefined,
		});
	}

	return normalized;
};

export const normalizeServer = (server: Server): Server => {
	const rawStats = (server.stats ?? {}) as Partial<MserveStats> & {
		players?: number;
		capacity?: number;
	};
	const resolvedFile = server.file?.trim() || 'server.jar';
	const provider = normalizeProvider(server.provider, resolvedFile);
	const playersOnline = toNullableNumber(rawStats.players_online ?? rawStats.players);
	const playersMax = toNullableNumber(rawStats.players_max ?? rawStats.capacity);
	const tps = toNullableNumber(rawStats.tps);
	const online =
		typeof rawStats.online === 'boolean'
			? rawStats.online
			: server.status === 'online' || server.status === 'starting';

	return {
		id: server.id?.trim() || generateServerId(),
		name: server.name,
		directory: server.directory,
		status: server.status ?? 'offline',
		// Client-owned scan data (worlds/plugins/datapacks/backups) is merged into
		// state from filesystem scans, so it's deduped here.
		backups: toUniqueBackups(server.backups),
		datapacks: toUniqueToggleFileList(server.datapacks),
		worlds: toUniqueToggleFileList(server.worlds),
		plugins: toUniqueToggleFileList(server.plugins),
		mods: toUniqueToggleFileList(server.mods),
		unbackedWorlds: server.unbackedWorlds,
		// Stats are live, UI-only runtime state — shaped/defaulted here.
		stats: {
			online,
			players_online: playersOnline,
			players_max: playersMax,
			server_version:
				toNullableString(rawStats.server_version) ?? toNullableString(provider.minecraft_version),
			provider_version:
				toNullableString(rawStats.provider_version) ?? toNullableString(provider.provider_version),
			tps,
			ram_used: toNullableNumber(rawStats.ram_used),
			heap_max_gb: toNullableNumber(rawStats.heap_max_gb),
			cpu_used: toNullableNumber(rawStats.cpu_used),
			uptime: rawStats.uptime ? toDate(rawStats.uptime) : null,
			worlds_size_bytes: Math.max(0, Number(rawStats.worlds_size_bytes) || 0),
			backups_size_bytes: Math.max(0, Number(rawStats.backups_size_bytes) || 0),
		},
		file: resolvedFile,
		provider,
		// Config fields below are authored by the Rust backend
		// (sanitize_mserve_value_config) or the create form, then persisted — they
		// arrive already sanitized, so they're trusted and copied verbatim rather
		// than re-clamped/re-deduped on every render.
		telemetry_host: server.telemetry_host,
		telemetry_port: server.telemetry_port,
		ram: server.ram,
		// Defaulted for servers persisted before auto RAM (they keep a fixed heap).
		ram_mode: normalizeRamMode(server.ram_mode),
		storage_limit: server.storage_limit,
		auto_backup: server.auto_backup,
		auto_backup_interval: server.auto_backup_interval,
		// Defaulted here (not copied verbatim) because servers persisted by
		// older app versions don't have these fields yet.
		backup_policy: normalizeBackupPolicy(server.backup_policy),
		backup_max_count: Math.max(0, Math.round(Number(server.backup_max_count) || 0)),
		backup_max_age_days: Math.max(0, Math.round(Number(server.backup_max_age_days) || 0)),
		backup_scope: normalizeBackupScope(server.backup_scope),
		auto_restart: server.auto_restart,
		// Defaulted for servers persisted before sleep mode existed.
		sleep_enabled: server.sleep_enabled ?? false,
		sleep_idle_minutes: Math.max(1, Math.round(Number(server.sleep_idle_minutes) || DEFAULT_SLEEP_IDLE_MINUTES)),
		// Not trimmed: leading spaces are the MOTD editor's alignment padding.
		sleep_motd: server.sleep_motd?.trim() ? server.sleep_motd : DEFAULT_SLEEP_MOTD,
		java_installation: server.java_installation?.trim() || undefined,
		custom_flags: server.custom_flags,
		created_at: toIsoDateString(server.created_at),
		whitelist_join_prompt: normalizeWhitelistJoinPrompt(server.whitelist_join_prompt),
	};
};
