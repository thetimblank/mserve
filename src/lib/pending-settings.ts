/**
 * Pending settings: changes saved while a server's JVM runs. The backend stages
 * them in the server's `.mserve-pending.json` and applies them right before the
 * next start (see `support/pending_settings.rs`); the settings page shows them
 * in place of the saved values, with a "Pending" badge.
 */

import { invoke } from '@tauri-apps/api/core';

import type { Server, ServerStatus } from '@/data/servers';
import type { Provider } from '@/lib/mserve-schema';
import { resolveConfigFileSectionId } from '@/lib/server-config-files';
import { createProvider } from '@/lib/server-provider';

/**
 * A staged change to one row of a player list (ops.json, banned-players.json,
 * banned-ips.json), merged into the file at the next start. The row is matched
 * by UUID, then by name, or by IP for an IP ban.
 */
export type PendingFileRow = {
	change: 'add' | 'update' | 'remove';
	uuid?: string;
	name?: string;
	ip?: string;
	values?: Record<string, unknown>;
};

/** A staged config file: row changes to a player list, or a whole edited file. */
export type PendingFile =
	| { kind: 'rows'; rows: Record<string, PendingFileRow> }
	| { kind: 'text'; content: string; baseHash: string };

/** `get_pending_settings`: mserve.json keys (snake_case values), server.properties keys, the jar, staged files. */
export type PendingSettings = {
	count: number;
	mserve?: Record<string, unknown>;
	properties?: Record<string, string>;
	jar?: { sourceName: string };
	/** By file name. */
	files?: Record<string, PendingFile>;
};

export const NO_PENDING_SETTINGS: PendingSettings = { count: 0 };

/** The toast for a save that was staged. */
export const PENDING_SAVE_MESSAGE = 'Saved. Applies on the next start.';

/**
 * A JVM runs (starting, online, stopping, or running outside mserve, which reads
 * as online): saves are staged. Offline, crashed and sleeping servers save directly.
 */
export const isJvmRunningStatus = (status: ServerStatus): boolean =>
	status === 'online' || status === 'starting' || status === 'closing';

export const fetchPendingSettings = (directory: string) =>
	invoke<PendingSettings>('get_pending_settings', { directory });

export const discardPendingSettings = (directory: string) =>
	invoke<void>('discard_pending_settings', { directory });

export const describePendingCount = (count: number) =>
	count === 1 ? '1 change applies on the next start' : `${count} changes apply on the next start`;

const pendingValue = (pending: PendingSettings, key: string) =>
	pending.mserve && Object.prototype.hasOwnProperty.call(pending.mserve, key) ? pending.mserve[key] : undefined;

/** The provider fields that a pending provider changes, compared to the saved one. */
export const resolvePendingProviderFields = (pending: PendingSettings, saved: Provider): Set<keyof Provider> => {
	const staged = pendingValue(pending, 'provider');
	const changed = new Set<keyof Provider>();
	if (!staged || typeof staged !== 'object') return changed;
	const next = staged as Partial<Provider>;
	for (const key of Object.keys(next) as (keyof Provider)[]) {
		if (key === 'file') continue;
		if (JSON.stringify(next[key] ?? null) !== JSON.stringify(saved[key] ?? null)) changed.add(key);
	}
	return changed;
};

/** `server` with its pending mserve.json values in place of the saved ones. */
export const overlayPendingOnServer = (server: Server, pending: PendingSettings): Server => {
	if (!pending.mserve) return server;
	const next: Server = { ...server };
	const take = <K extends keyof Server>(key: K, map: (value: unknown) => Server[K] | undefined) => {
		const value = pendingValue(pending, key as string);
		if (value === undefined) return;
		const mapped = map(value);
		if (mapped !== undefined) next[key] = mapped;
	};
	const asNumber = (value: unknown) => (typeof value === 'number' ? value : undefined);
	take('ram', asNumber);
	take('ram_mode', (value) => (value === 'auto' || value === 'manual' ? value : undefined));
	take('auto_restart', (value) => (typeof value === 'boolean' ? value : undefined));
	take('custom_flags', (value) =>
		Array.isArray(value) ? value.filter((flag): flag is string => typeof flag === 'string') : undefined,
	);
	take('telemetry_host', (value) => (typeof value === 'string' ? value : undefined));
	take('telemetry_port', asNumber);
	return overlayPendingJavaFields(next, pending);
};

/** What picks a server's Java (provider, override), plus where to find its pending set. */
type LaunchJavaInput = {
	provider?: Server['provider'];
	java_installation?: Server['java_installation'];
	file?: Server['file'];
	directory?: Server['directory'];
};

/** `server` with the pending provider and Java override applied. */
const overlayPendingJavaFields = <T extends LaunchJavaInput>(server: T, pending: PendingSettings): T => {
	const next: T = { ...server };
	if (pendingValue(pending, 'java_installation') !== undefined) {
		const java = pendingValue(pending, 'java_installation');
		next.java_installation = typeof java === 'string' ? java : undefined;
	}
	const provider = pendingValue(pending, 'provider');
	if (provider && typeof provider === 'object') {
		next.provider = createProvider(provider as Provider, { file: server.file });
	}
	return next;
};

/**
 * `server` with the provider and Java override the next start runs with: the
 * start applies the pending set before it launches, so the Java to pass is
 * picked for those. Keeps the saved values when the set can't be read.
 */
export const resolveLaunchJavaFields = async <T extends LaunchJavaInput>(server: T): Promise<T> => {
	if (!server.directory) return server;
	try {
		const pending = await fetchPendingSettings(server.directory);
		return pending?.mserve ? overlayPendingJavaFields(server, pending) : server;
	} catch {
		return server;
	}
};

const pendingFile = (pending: PendingSettings, fileName: string): PendingFile | undefined => {
	const files = pending.files;
	const name = fileName.trim().toLowerCase();
	return files && Object.prototype.hasOwnProperty.call(files, name) ? files[name] : undefined;
};

/** True when a config file has staged changes (whole, or some of its rows). */
export const isPendingFile = (pending: PendingSettings, fileName: string): boolean =>
	pendingFile(pending, fileName) !== undefined;

const sameText = (left: unknown, right: string | undefined) =>
	typeof left === 'string' && !!right?.trim() && left.trim().toLowerCase() === right.trim().toLowerCase();

/**
 * True when a player list row, as the editor shows it, has a staged change: an
 * add or an update the next start merges in. Matched like the backend does: by
 * IP for an IP ban, else by UUID, falling back to the name.
 */
export const isPendingListRow = (
	pending: PendingSettings,
	fileName: string,
	values: Record<string, string | undefined>,
): boolean => {
	const file = pendingFile(pending, fileName);
	if (file?.kind !== 'rows') return false;
	const rows = Object.values(file.rows).filter((row) => row.change !== 'remove');
	if (fileName.trim().toLowerCase() === 'banned-ips.json') return rows.some((row) => sameText(row.ip, values.ip));
	return (
		rows.some((row) => sameText(row.uuid, values.uuid)) || rows.some((row) => sameText(row.name, values.name))
	);
};

/** Which settings sections hold pending changes (by section id). */
export const resolvePendingSectionIds = (pending: PendingSettings, server: Server): Set<string> => {
	const sections = new Set<string>();
	const has = (key: string) => pendingValue(pending, key) !== undefined;
	if (has('ram') || has('ram_mode') || has('auto_restart') || pending.jar) sections.add('general');
	if (has('java_installation') || has('custom_flags')) sections.add('java-provider');
	if (has('telemetry_host') || has('telemetry_port') || has('rcon_enabled')) sections.add('telemetry-rcon');
	if (has('seamless_wake')) sections.add('sleep');
	const providerFields = resolvePendingProviderFields(pending, server.provider);
	if (providerFields.has('supported_telemetry')) sections.add('telemetry-rcon');
	if ([...providerFields].some((field) => field !== 'supported_telemetry')) {
		// The jar update changes the version alongside the jar (General).
		sections.add(pending.jar ? 'general' : 'java-provider');
	}
	const properties = Object.keys(pending.properties ?? {});
	if (properties.length > 0) sections.add('server-properties');
	if (properties.includes('motd')) sections.add('server-list');
	for (const fileName of Object.keys(pending.files ?? {})) {
		const section = resolveConfigFileSectionId(fileName);
		if (section) sections.add(section);
	}
	return sections;
};
