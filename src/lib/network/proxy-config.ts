/**
 * A proxy's own config: velocity.toml, or BungeeCord's (and Waterfall's)
 * config.yml. Reads what the Network tab shows and writes the values it
 * manages: the public port, the backend list, their try order and forwarding.
 * Server entries the user added by hand are kept.
 */
import * as TOML from '@iarna/toml';

import { resolveProvider } from '@/lib/server-provider';
import { patchTomlText } from '@/lib/toml-patch';
import { FORWARDING_SECRET_FILE } from '@/lib/network-schema';
import { editYaml, isRecord, readYaml } from './yaml-edit';

export type ProxyKind = 'velocity' | 'bungeecord';

export const resolveProxyKind = (server: { provider?: Parameters<typeof resolveProvider>[0] }): ProxyKind | null => {
	const name = resolveProvider(server.provider ?? null)?.name;
	return name === 'velocity' || name === 'bungeecord' ? name : null;
};

export const PROXY_CONFIG_FILES: Record<ProxyKind, string> = {
	velocity: 'velocity.toml',
	bungeecord: 'config.yml',
};

export const PROXY_DEFAULT_PORTS: Record<ProxyKind, number> = { velocity: 25565, bungeecord: 25577 };

export type ProxyServerEntry = { name: string; address: string };

export type ProxyConfig = {
	exists: boolean;
	/** `null` when the file doesn't say. */
	port: number | null;
	/** Whether the proxy checks players' Minecraft accounts. */
	onlineMode: boolean;
	servers: ProxyServerEntry[];
	tryOrder: string[];
};

/** `host:port`, where a missing port means 25565 (both proxies read it so). */
export const parseHostPort = (value: unknown): { host: string; port: number } | null => {
	if (typeof value !== 'string') return null;
	const text = value.trim();
	const match = /^\[([^\]]+)\](?::(\d+))?$/.exec(text) ?? /^([^:]+)(?::(\d+))?$/.exec(text);
	if (!match) return null;
	const port = match[2] === undefined ? 25565 : Number(match[2]);
	return Number.isInteger(port) && port > 0 && port <= 65535 ? { host: match[1], port } : null;
};

const withPort = (address: unknown, port: number) => {
	const host = parseHostPort(address)?.host ?? '0.0.0.0';
	return `${host.includes(':') ? `[${host}]` : host}:${port}`;
};

/** Entries the proxy writes into a new config. They point at servers that don't exist. */
const PLACEHOLDERS: Record<ProxyKind, Record<string, string>> = {
	velocity: { lobby: '127.0.0.1:30066', factions: '127.0.0.1:30067', minigames: '127.0.0.1:30068' },
	bungeecord: { lobby: 'localhost:25565' },
};

export const isPlaceholderEntry = (kind: ProxyKind, entry: ProxyServerEntry) =>
	PLACEHOLDERS[kind][entry.name] === entry.address;

type TomlTable = Record<string, unknown>;

const parseToml = (text: string | null): TomlTable => (text === null ? {} : (TOML.parse(text) as TomlTable));

const strings = (value: unknown): string[] =>
	Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : [];

const listeners = (root: Record<string, unknown>) =>
	Array.isArray(root.listeners) ? root.listeners.map((item) => (isRecord(item) ? item : {})) : [];

/** Throws when the file can't be parsed: it must not be rewritten from scratch then. */
export const readProxyConfig = (kind: ProxyKind, text: string | null): ProxyConfig => {
	if (kind === 'velocity') {
		const root = parseToml(text);
		const table = isRecord(root.servers) ? root.servers : {};
		return {
			exists: text !== null,
			port: parseHostPort(root.bind)?.port ?? null,
			onlineMode: root['online-mode'] !== false,
			servers: Object.entries(table).flatMap(([name, address]) =>
				typeof address === 'string' ? [{ name, address }] : [],
			),
			tryOrder: strings(table.try),
		};
	}

	const root = readYaml(text);
	const listener = listeners(root)[0];
	const table = isRecord(root.servers) ? root.servers : {};
	return {
		exists: text !== null,
		port: parseHostPort(listener?.host)?.port ?? null,
		onlineMode: root.online_mode !== false,
		servers: Object.entries(table).flatMap(([name, entry]) =>
			isRecord(entry) && typeof entry.address === 'string' ? [{ name, address: entry.address }] : [],
		),
		tryOrder: strings(listener?.priorities),
	};
};

export type ProxyMember = {
	alias: string;
	address: string;
	inTry: boolean;
};

export type ProxyDesired = {
	port: number;
	/** The backends in card order. */
	members: ProxyMember[];
	/** Names of backends that left the network: their entries are dropped. */
	removed: string[];
};

/**
 * The try list: the backends in card order take the places the backends had,
 * and entries the user added by hand keep theirs.
 */
export const mergeTryOrder = (
	current: string[],
	wanted: string[],
	memberNames: Set<string>,
	isKept: (name: string) => boolean,
): string[] => {
	const queue = [...wanted];
	const result: string[] = [];
	let afterLastSlot = 0;
	for (const name of current) {
		if (memberNames.has(name)) {
			const next = queue.shift();
			if (next !== undefined) result.push(next);
			afterLastSlot = result.length;
		} else if (isKept(name)) {
			result.push(name);
		}
	}
	result.splice(afterLastSlot, 0, ...queue);
	return result;
};

/** What the edit drops and keeps, the same for both proxies. */
const resolveEntries = (kind: ProxyKind, config: ProxyConfig, desired: ProxyDesired) => {
	const memberNames = new Set(desired.members.map((member) => member.alias));
	const dropped = new Set(desired.removed.filter((name) => !memberNames.has(name)));
	// The made-up entries of a new config go once there are real backends.
	if (desired.members.length > 0) {
		for (const entry of config.servers) {
			if (!memberNames.has(entry.name) && isPlaceholderEntry(kind, entry)) dropped.add(entry.name);
		}
	}
	const known = new Set([...config.servers.map((entry) => entry.name), ...memberNames]);
	for (const name of dropped) known.delete(name);
	const wanted = desired.members.filter((member) => member.inTry).map((member) => member.alias);
	const tryOrder = (current: string[]) =>
		mergeTryOrder(current, wanted, memberNames, (name) => known.has(name));
	return { memberNames, dropped, known, tryOrder };
};

const sameList = (left: unknown, right: string[]) =>
	Array.isArray(left) && left.length === right.length && left.every((value, index) => value === right[index]);

const newVelocityConfig = (desired: ProxyDesired) => {
	const table: TomlTable = {};
	for (const member of desired.members) table[member.alias] = member.address;
	table.try = desired.members.filter((member) => member.inTry).map((member) => member.alias);
	const head = TOML.stringify({
		'config-version': '2.7',
		bind: `0.0.0.0:${desired.port}`,
		'online-mode': true,
		'player-info-forwarding-mode': 'modern',
		'forwarding-secret-file': FORWARDING_SECRET_FILE,
	});
	const servers = TOML.stringify({ servers: table } as unknown as TOML.JsonMap);
	// Both tables must exist: without them Velocity uses its example entries and
	// refuses to start.
	return `${head}\n${servers.trimEnd()}\n\n[forced-hosts]\n`;
};

const buildVelocity = (text: string | null, desired: ProxyDesired, removalsOnly: boolean): string | null => {
	if (text === null) return removalsOnly ? null : newVelocityConfig(desired);

	const previous = parseToml(text);
	const root = parseToml(text);
	const config = readProxyConfig('velocity', text);
	const { dropped, known, tryOrder } = resolveEntries(
		'velocity',
		config,
		removalsOnly ? { ...desired, members: [] } : desired,
	);

	const servers: TomlTable = isRecord(root.servers) ? { ...root.servers } : {};
	for (const name of dropped) delete servers[name];
	if (!removalsOnly) {
		if (config.port !== desired.port) root.bind = withPort(root.bind, desired.port);
		if (root['player-info-forwarding-mode'] !== 'modern') root['player-info-forwarding-mode'] = 'modern';
		if (root['forwarding-secret-file'] !== FORWARDING_SECRET_FILE) {
			root['forwarding-secret-file'] = FORWARDING_SECRET_FILE;
		}
		for (const member of desired.members) servers[member.alias] = member.address;
	}
	const current = config.tryOrder;
	const next = removalsOnly ? current.filter((name) => known.has(name)) : tryOrder(current);
	if (!sameList(servers.try, next)) servers.try = next;
	root.servers = servers;

	const forced = isRecord(root['forced-hosts']) ? { ...root['forced-hosts'] } : {};
	for (const [host, targets] of Object.entries(forced)) {
		const list = typeof targets === 'string' ? [targets] : strings(targets);
		if (!list.some((name) => dropped.has(name))) continue;
		const kept = list.filter((name) => !dropped.has(name));
		if (kept.length > 0) forced[host] = kept;
		else delete forced[host];
	}
	root['forced-hosts'] = forced;

	if (JSON.stringify(previous) === JSON.stringify(root)) return null;
	// Patch the existing file so Velocity's documentation comments survive.
	return patchTomlText(text, root) ?? `${TOML.stringify(root as TOML.JsonMap).trimEnd()}\n`;
};

const buildBungee = (text: string | null, desired: ProxyDesired, removalsOnly: boolean): string | null => {
	if (text === null && removalsOnly) return null;
	const config = readProxyConfig('bungeecord', text);
	const { dropped, known, tryOrder } = resolveEntries(
		'bungeecord',
		config,
		removalsOnly ? { ...desired, members: [] } : desired,
	);
	// BungeeCord matches server names without case.
	const isDropped = (name: unknown) =>
		typeof name === 'string' && [...dropped].some((gone) => gone.toLowerCase() === name.toLowerCase());

	return editYaml(text, (yaml) => {
		for (const name of dropped) yaml.remove(['servers', name]);
		if (!removalsOnly) {
			yaml.set(['ip_forward'], true);
			if (text === null) yaml.set(['online_mode'], true);
			for (const member of desired.members) {
				if (yaml.get(['servers', member.alias]) === undefined) {
					yaml.set(['servers', member.alias], {
						motd: member.alias,
						address: member.address,
						restricted: false,
					});
				} else {
					yaml.set(['servers', member.alias, 'address'], member.address);
				}
			}
		}

		if (!Array.isArray(yaml.get(['listeners']))) {
			if (removalsOnly) return;
			yaml.set(['listeners'], [{ host: `0.0.0.0:${desired.port}`, priorities: [] }]);
		}
		const count = (yaml.get(['listeners']) as unknown[]).length;
		if (!removalsOnly && config.port !== desired.port) {
			yaml.set(['listeners', 0, 'host'], withPort(yaml.get(['listeners', 0, 'host']), desired.port));
		}

		for (let index = 0; index < count; index += 1) {
			const current = strings(yaml.get(['listeners', index, 'priorities']));
			let next = current.filter((name) => !isDropped(name));
			if (index === 0 && !removalsOnly) next = tryOrder(current);
			// An empty list makes BungeeCord add "lobby", and it won't start if
			// no server has that name.
			if (next.length === 0 && known.size > 0) {
				next = [desired.members.find((member) => known.has(member.alias))?.alias ?? [...known][0]];
			}
			if (!sameList(current, next)) yaml.set(['listeners', index, 'priorities'], next);

			const forced = yaml.get(['listeners', index, 'forced_hosts']);
			if (!isRecord(forced)) continue;
			for (const [host, target] of Object.entries(forced)) {
				if (isDropped(target)) yaml.remove(['listeners', index, 'forced_hosts', host]);
			}
		}
	});
};

/**
 * The config with `desired` applied, or `null` when nothing changes. With
 * `removalsOnly`, only the entries of backends that left are dropped. A missing
 * file is created with the values the proxy needs.
 */
export const buildProxyConfig = (
	kind: ProxyKind,
	text: string | null,
	desired: ProxyDesired,
	removalsOnly = false,
): string | null =>
	kind === 'velocity'
		? buildVelocity(text, desired, removalsOnly)
		: buildBungee(text, desired, removalsOnly);
