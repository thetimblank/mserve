/**
 * Where each server type keeps its server-list message, and how the Server list
 * settings read and write it: server.properties (legacy section-sign codes) for game
 * servers, velocity.toml (MiniMessage) for Velocity, config.yml (`&` codes on
 * every listener) for BungeeCord and Waterfall.
 */

import * as TOML from '@iarna/toml';
import { invoke } from '@tauri-apps/api/core';

import { readManagedConfigFile, writeManagedConfigFile } from '@/components/server-config-file-editor/file-operations';
import { parsePropertiesMap } from '@/components/server-config-file-editor/properties-config';
import { patchBungeeListenersMotd, readBungeeListenerMotds } from '@/lib/bungee-config-yaml';
import {
	getEditableAmpersandMotdValue,
	getEditableMotdValue,
	getStoredAmpersandMotdValue,
	getStoredMotdValue,
	type MotdFormat,
} from '@/lib/motd-format';
import type { ProviderName } from '@/lib/mserve-schema';
import type { ManagedConfigFileStatus } from '@/lib/server-config-files';
import { isProxyProvider } from '@/lib/server-provider';
import { patchTomlText } from '@/lib/toml-patch';

/** Velocity's own default for a velocity.toml without a `motd`. */
export const VELOCITY_DEFAULT_MOTD = '<#09add3>A Velocity Server';

export type LoadedServerListMotd = {
	/** The message in the editor's format. */
	value: string;
	/** The file as read, which a save patches. Null when the file doesn't exist yet. */
	content: string | null;
	/** How many listeners share the message (config.yml only). */
	listenerCount?: number;
	/** The last save was staged for the next start (the server's JVM was running). */
	staged?: boolean;
	/** What the last save has to tell, like a changed file kept as a backup. */
	warning?: string | null;
};

export type ServerListMotdSource = {
	kind: 'server-properties' | 'velocity-toml' | 'bungee-config-yml';
	fileName: string;
	format: MotdFormat;
	/**
	 * A server that never started has no server.properties, and saving creates
	 * it. A proxy's file is written by the proxy itself on its first start, so
	 * mserve doesn't make one up.
	 */
	creatableBeforeFirstStart: boolean;
	load: (directory: string) => Promise<LoadedServerListMotd>;
	save: (directory: string, loaded: LoadedServerListMotd, value: string) => Promise<LoadedServerListMotd>;
};

const fileExists = async (directory: string, fileName: string) => {
	const files = await invoke<ManagedConfigFileStatus[]>('scan_managed_server_config_files', { directory });
	return files.some((file) => file.fileName === fileName && file.exists);
};

const SERVER_PROPERTIES_SOURCE: ServerListMotdSource = {
	kind: 'server-properties',
	fileName: 'server.properties',
	format: 'legacy',
	creatableBeforeFirstStart: true,
	load: async (directory) => {
		if (!(await fileExists(directory, 'server.properties'))) return { value: '', content: null };
		const { content } = await readManagedConfigFile(directory, 'server.properties');
		return { value: getEditableMotdValue(parsePropertiesMap(content).get('motd') ?? '', 'legacy'), content };
	},
	// The backend's property update keeps the rest of the file (and its encoding) as is.
	save: async (directory, loaded, value) => {
		const outcome = await invoke<{ staged: boolean } | undefined>('apply_server_properties', {
			payload: { directory, updates: [{ key: 'motd', value: getStoredMotdValue(value, 'legacy') }] },
		});
		return { ...loaded, value, staged: outcome?.staged ?? false };
	},
};

const VELOCITY_TOML_SOURCE: ServerListMotdSource = {
	kind: 'velocity-toml',
	fileName: 'velocity.toml',
	format: 'minimessage',
	creatableBeforeFirstStart: false,
	load: async (directory) => {
		if (!(await fileExists(directory, 'velocity.toml'))) return { value: '', content: null };
		const { content } = await readManagedConfigFile(directory, 'velocity.toml');
		const { motd } = TOML.parse(content);
		return {
			value: getEditableMotdValue(typeof motd === 'string' ? motd : VELOCITY_DEFAULT_MOTD, 'minimessage'),
			content,
		};
	},
	save: async (directory, loaded, value) => {
		if (loaded.content === null) throw new Error('Start the proxy once so it creates velocity.toml.');
		const root = TOML.parse(loaded.content);
		const next = { ...root, motd: getStoredMotdValue(value, 'minimessage') };
		// Like the velocity.toml editor: patch in place, keeping comments, unless the layout can't be.
		const content = patchTomlText(loaded.content, next) ?? `${TOML.stringify(next).trimEnd()}\n`;
		const saved = await writeManagedConfigFile(directory, 'velocity.toml', content, loaded.content);
		return { ...loaded, value, content: saved.content, staged: saved.staged ?? false, warning: saved.warning };
	},
};

const BUNGEE_CONFIG_SOURCE: ServerListMotdSource = {
	kind: 'bungee-config-yml',
	fileName: 'config.yml',
	format: 'legacy',
	creatableBeforeFirstStart: false,
	load: async (directory) => {
		if (!(await fileExists(directory, 'config.yml'))) return { value: '', content: null };
		const { content } = await readManagedConfigFile(directory, 'config.yml');
		const motds = readBungeeListenerMotds(content);
		// Fail now, not on save, when the file's layout can't be patched.
		patchBungeeListenersMotd(content, motds[0]);
		return { value: getEditableAmpersandMotdValue(motds[0]), content, listenerCount: motds.length };
	},
	save: async (directory, loaded, value) => {
		if (loaded.content === null) throw new Error('Start the proxy once so it creates config.yml.');
		const content = patchBungeeListenersMotd(loaded.content, getStoredAmpersandMotdValue(value));
		const saved = await writeManagedConfigFile(directory, 'config.yml', content, loaded.content);
		return { ...loaded, value, content: saved.content, staged: saved.staged ?? false, warning: saved.warning };
	},
};

/**
 * The message's file and format for a provider. Null for a proxy whose config
 * mserve doesn't know (none today).
 */
export const resolveServerListMotdSource = (providerName: ProviderName): ServerListMotdSource | null => {
	if (providerName === 'velocity') return VELOCITY_TOML_SOURCE;
	// Waterfall is detected as BungeeCord: it is a fork with the same config.yml.
	if (providerName === 'bungeecord') return BUNGEE_CONFIG_SOURCE;
	return isProxyProvider(providerName) ? null : SERVER_PROPERTIES_SOURCE;
};
