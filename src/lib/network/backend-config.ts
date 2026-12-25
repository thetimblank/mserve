/**
 * What a backend's own files need behind a proxy, and what to put back when it
 * leaves the network.
 *
 * - server.properties: the assigned port, `online-mode=false` (the proxy checks
 *   accounts) and `server-ip` on loopback so only the proxy can reach it.
 * - Velocity (modern forwarding): Paper's `proxies.velocity`, and spigot.yml
 *   `settings.bungeecord` off.
 * - BungeeCord (legacy forwarding): spigot.yml `settings.bungeecord` on, Paper's
 *   `proxies.bungee-cord.online-mode` matching the proxy, Velocity forwarding off.
 * - Paper before 1.19 keeps both in paper.yml.
 */
import { parsePropertiesMap } from '@/components/server-config-file-editor/properties-config';
import { resolveProvider } from '@/lib/server-provider';
import { isLoopbackHost } from '@/lib/network-diagnostics';
import { PAPER_GLOBAL_CONFIG_RELATIVE, type BackendOriginal } from '@/lib/network-schema';
import type { Provider } from '@/lib/mserve-schema';
import type { ProxyKind } from './proxy-config';
import { editYaml, getPath, readYaml, type YamlEditor } from './yaml-edit';

export const SPIGOT_CONFIG_FILE = 'spigot.yml';
export const PAPER_LEGACY_CONFIG_FILE = 'paper.yml';

export type BackendFiles = {
	/** `null` for a file that doesn't exist, or one this backend never needs. */
	properties: string | null;
	spigot: string | null;
	paperGlobal: string | null;
	paper: string | null;
	/** mserve.json `telemetry_port`: the port mserve checks the server on. */
	checkedPort: number | null;
};

export const NO_BACKEND_FILES: BackendFiles = {
	properties: null,
	spigot: null,
	paperGlobal: null,
	paper: null,
	checkedPort: null,
};

type Backend = { provider: Provider };

type Software = 'paper' | 'spigot' | 'other';

export const getBackendSoftware = (server: Backend): Software => {
	const name = resolveProvider(server.provider)?.name;
	if (name === 'paper' || name === 'folia' || name === 'purpur') return 'paper';
	return name === 'spigot' ? 'spigot' : 'other';
};

/** `-1`, `0` or `1` against `[major, minor, patch]`, or `null` for a version that doesn't read as one. */
const compareMinecraft = (version: string | undefined, target: number[]): number | null => {
	const match = /^(\d+)\.(\d+)(?:\.(\d+))?/.exec(version?.trim() ?? '');
	if (!match) return null;
	const parts = [Number(match[1]), Number(match[2]), Number(match[3] ?? 0)];
	for (let index = 0; index < 3; index += 1) {
		const difference = parts[index] - (target[index] ?? 0);
		if (difference !== 0) return Math.sign(difference);
	}
	return 0;
};

/** Which Paper config holds the forwarding settings, or `null` when the server has none. */
export const getPaperConfigFile = (server: Backend, files: BackendFiles): string | null => {
	if (getBackendSoftware(server) !== 'paper') return null;
	const age = compareMinecraft(server.provider.minecraft_version, [1, 19]);
	if (age !== null) return age < 0 ? PAPER_LEGACY_CONFIG_FILE : PAPER_GLOBAL_CONFIG_RELATIVE;
	if (files.paperGlobal !== null) return PAPER_GLOBAL_CONFIG_RELATIVE;
	return files.paper !== null ? PAPER_LEGACY_CONFIG_FILE : PAPER_GLOBAL_CONFIG_RELATIVE;
};

/** Why a backend can't receive players' identities from this proxy, or `null` when it can. */
export const getForwardingProblem = (proxy: ProxyKind, server: Backend & { name: string }): string | null => {
	const software = getBackendSoftware(server);
	if (proxy === 'bungeecord') {
		return software === 'other'
			? `${server.name} can't take BungeeCord forwarding, so players join it with a different identity (offline UUIDs, no skins). Use Paper, Purpur, Folia or Spigot.`
			: null;
	}
	const tooOld = (compareMinecraft(server.provider.minecraft_version, [1, 13, 1]) ?? 0) < 0;
	return software === 'paper' && !tooOld
		? null
		: `${server.name} can't take Velocity's secure forwarding, so players can't join it through this proxy without a forwarding mod (FabricProxy-Lite for Fabric, Proxy Compatible Forge for Forge). Use Paper, Purpur or Folia 1.13.1 or newer.`;
};

export type FileEdit = {
	/** File name in the server folder, or `telemetry_port`. */
	target: string;
	method: 'managed' | 'network' | 'port';
	before: string | null;
	after: string;
	summary: string[];
};

export const CHECKED_PORT_TARGET = 'telemetry_port';

/**
 * `text` with each key set, on its own line or appended. Every other line
 * (comments, order, the user's own keys) stays. The values set here (ports,
 * booleans, addresses) need no `.properties` escaping.
 */
const setProperties = (text: string, updates: [string, string][]) => {
	const newline = text.includes('\r\n') ? '\r\n' : '\n';
	const lines = text === '' ? [] : text.replace(/\r?\n$/, '').split(/\r?\n/);
	for (const [key, value] of updates) {
		const escaped = key.replace(/[.]/g, '\\.');
		const entry = new RegExp(`^\\s*${escaped}(?=[\\s=:]|$)`);
		let found = false;
		for (let index = 0; index < lines.length; index += 1) {
			if (!entry.test(lines[index])) continue;
			lines[index] = `${key}=${value}`;
			found = true;
		}
		if (!found) lines.push(`${key}=${value}`);
	}
	return `${lines.join(newline)}${newline}`;
};

const propertiesEdit = (existing: string | null, updates: [string, string][]): FileEdit | null => {
	const values = existing === null ? new Map<string, string>() : parsePropertiesMap(existing);
	const changed = updates.filter(([key, value]) => (values.get(key) ?? '') !== value);
	if (changed.length === 0) return null;
	return {
		target: 'server.properties',
		method: 'managed',
		before: existing,
		after: setProperties(existing ?? '', changed),
		summary: changed.map(([key, value]) => `${key}=${value}`),
	};
};

/** An edit of a YAML file, with a summary line per value that changed. */
const yamlEdit = (
	target: string,
	method: FileEdit['method'],
	existing: string | null,
	updates: [path: string[], value: unknown][],
): FileEdit | null => {
	const current = readYaml(existing);
	const changed = updates.filter(([path, value]) => getPath(current, path) !== value);
	if (changed.length === 0) return null;
	const after = editYaml(existing, (yaml: YamlEditor) => {
		for (const [path, value] of changed) yaml.set(path, value);
	});
	if (after === null) return null;
	return {
		target,
		method,
		before: existing,
		after,
		summary: changed.map(([path, value]) =>
			path[path.length - 1] === 'secret' ? `${path.join('.')} updated` : `${path.join('.')}: ${String(value)}`,
		),
	};
};

const checkedPortEdit = (current: number | null, port: number): FileEdit | null =>
	current === port
		? null
		: {
				target: CHECKED_PORT_TARGET,
				method: 'port',
				before: current === null ? null : String(current),
				after: String(port),
				summary: [`mserve checks port ${port}`],
			};

/** The edit of the port mserve checks, for the proxy too. */
export const buildCheckedPortEdit = checkedPortEdit;

const paperEdit = (file: string, files: BackendFiles, updates: [string[], unknown][]) =>
	file === PAPER_LEGACY_CONFIG_FILE
		? yamlEdit(file, 'network', files.paper, updates)
		: yamlEdit(file, 'network', files.paperGlobal, updates);

export type ForwardingSettings = {
	proxy: ProxyKind;
	/** Whether the proxy checks accounts; Paper must be told the same. */
	proxyOnlineMode: boolean;
	secret: string;
};

/** The edits that put a backend behind the proxy. Only values that differ are written. */
export const planBackendJoin = (
	server: Backend,
	member: { host: string; port: number },
	files: BackendFiles,
	forwarding: ForwardingSettings,
): FileEdit[] => {
	const software = getBackendSoftware(server);
	const velocity = forwarding.proxy === 'velocity';

	const properties: [string, string][] = [
		['server-port', String(member.port)],
		['online-mode', 'false'],
	];
	// A backend on another address stays reachable there, or the proxy couldn't connect.
	if (isLoopbackHost(member.host)) properties.push(['server-ip', member.host]);

	const edits: (FileEdit | null)[] = [propertiesEdit(files.properties, properties)];

	const spigot = readYaml(files.spigot);
	const bungeecord = getPath(spigot, ['settings', 'bungeecord']) === true;
	if (software !== 'other' && (velocity ? bungeecord : !bungeecord)) {
		edits.push(yamlEdit(SPIGOT_CONFIG_FILE, 'managed', files.spigot, [[['settings', 'bungeecord'], !velocity]]));
	}

	const paperFile = getPaperConfigFile(server, files);
	if (paperFile) {
		const legacy = paperFile === PAPER_LEGACY_CONFIG_FILE;
		const current = readYaml(legacy ? files.paper : files.paperGlobal);
		const velocityPath = legacy ? ['settings', 'velocity-support'] : ['proxies', 'velocity'];
		const bungeeOnline = legacy ? ['settings', 'bungee-online-mode'] : ['proxies', 'bungee-cord', 'online-mode'];
		const tooOldForVelocity = (compareMinecraft(server.provider.minecraft_version, [1, 13, 1]) ?? 0) < 0;
		const updates: [string[], unknown][] = [];
		if (velocity && !tooOldForVelocity) {
			updates.push(
				[[...velocityPath, 'enabled'], true],
				[[...velocityPath, 'online-mode'], forwarding.proxyOnlineMode],
				[[...velocityPath, 'secret'], forwarding.secret],
			);
		} else if (!velocity) {
			if (getPath(current, [...velocityPath, 'enabled']) === true) {
				updates.push([[...velocityPath, 'enabled'], false]);
			}
			// Paper's default is true, so it is only written when it must differ.
			if ((getPath(current, bungeeOnline) ?? true) !== forwarding.proxyOnlineMode) {
				updates.push([bungeeOnline, forwarding.proxyOnlineMode]);
			}
		}
		edits.push(paperEdit(paperFile, files, updates));
	}

	edits.push(checkedPortEdit(files.checkedPort, member.port));
	return edits.filter((edit): edit is FileEdit => edit !== null);
};

/**
 * The edits that make a backend safe to run on its own again: accounts checked
 * (unless it ran without before it joined), forwarding off, and its old address
 * and port (the port only when `port` is given, because it is free).
 */
export const planBackendRestore = (
	server: Backend,
	original: BackendOriginal | null,
	port: number | null,
	files: BackendFiles,
): FileEdit[] => {
	const properties: [string, string][] = [
		['online-mode', String(original?.onlineMode ?? true)],
		['server-ip', original?.serverIp ?? ''],
	];
	if (port !== null) properties.push(['server-port', String(port)]);

	const edits: (FileEdit | null)[] = [propertiesEdit(files.properties, properties)];

	if (getPath(readYaml(files.spigot), ['settings', 'bungeecord']) === true) {
		edits.push(yamlEdit(SPIGOT_CONFIG_FILE, 'managed', files.spigot, [[['settings', 'bungeecord'], false]]));
	}

	// Whichever Paper config has forwarding on, whatever the version says now.
	if (getBackendSoftware(server) === 'paper') {
		for (const [file, text, path] of [
			[PAPER_GLOBAL_CONFIG_RELATIVE, files.paperGlobal, ['proxies', 'velocity', 'enabled']],
			[PAPER_LEGACY_CONFIG_FILE, files.paper, ['settings', 'velocity-support', 'enabled']],
		] as const) {
			if (getPath(readYaml(text), [...path]) === true) {
				edits.push(yamlEdit(file, 'network', text, [[[...path], false]]));
			}
		}
	}

	if (port !== null) edits.push(checkedPortEdit(files.checkedPort, port));
	return edits.filter((edit): edit is FileEdit => edit !== null);
};

/**
 * The values to put back when the backend leaves, read as it joins. `null` when
 * the files already had it behind a proxy, so they aren't its own values.
 */
export const captureOriginal = (files: BackendFiles, currentPort: number | null): BackendOriginal | null => {
	const forwardingOn =
		getPath(readYaml(files.spigot), ['settings', 'bungeecord']) === true ||
		getPath(readYaml(files.paperGlobal), ['proxies', 'velocity', 'enabled']) === true ||
		getPath(readYaml(files.paper), ['settings', 'velocity-support', 'enabled']) === true;
	if (forwardingOn) return null;
	const values = files.properties === null ? new Map<string, string>() : parsePropertiesMap(files.properties);
	return {
		onlineMode: (values.get('online-mode') ?? 'true').toLowerCase() !== 'false',
		serverIp: values.get('server-ip') ?? '',
		port: currentPort,
	};
};
