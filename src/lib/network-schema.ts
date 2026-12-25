/**
 * Schema + helpers for server "networks": a proxy (Velocity or BungeeCord) plus
 * the backend servers wired behind it. A network is the source of truth the app
 * uses to assign backend ports and write forwarding config across the proxy and
 * each backend. See {@link file://./network/plan.ts}.
 */

type NetworkForwardingMode = 'modern';

interface NetworkForwarding {
	mode: NetworkForwardingMode;
	/** Shared Velocity modern-forwarding secret synced proxy <-> backends. */
	secret: string;
}

/** A backend's own settings from before it joined, put back when it leaves. */
export interface BackendOriginal {
	onlineMode: boolean;
	serverIp: string;
	port: number | null;
}

export interface NetworkMember {
	/** References a {@link Server} id; any provider can be a backend. */
	serverId: string;
	/** Address the proxy uses to reach this backend. Defaults to 127.0.0.1. */
	host: string;
	/** Auto-assigned backend port, unique within the network. */
	port: number;
	/** Whether this backend is part of the Velocity `try` fallback list. */
	inTry: boolean;
	/** Ordering within the `try` list (lower = tried first). */
	tryIndex: number;
	/** The backend's name in the proxy's config, kept once written. */
	alias?: string;
	/** `null` (or unset) when unknown: leaving then restores safe defaults. */
	original?: BackendOriginal | null;
}

/** A backend that left the network and whose config changes aren't all written yet. */
export interface RemovedMember {
	serverId: string;
	/** Its name in the proxy's config, or `null` to find it by address. */
	alias: string | null;
	host: string;
	port: number;
	original: BackendOriginal | null;
	/** Only the proxy's entry is dropped: the server was already gone. */
	proxyOnly?: boolean;
}

/**
 * A backend that only left mserve (its folder and settings are as they were).
 * Nothing is written for it; this is what it needs if it comes back.
 */
export interface RememberedMember {
	serverId: string;
	alias: string | null;
	/** Its entry stays in the proxy's config, so the port isn't given away. */
	port: number;
	original: BackendOriginal | null;
}

export interface NetworkNodePosition {
	x: number;
	y: number;
}

export interface ManagedNetwork {
	id: string;
	name: string;
	created_at: string;
	updated_at: string;
	/** References the {@link Server} id of a Velocity proxy, or null. */
	proxyServerId: string | null;
	members: NetworkMember[];
	forwarding: NetworkForwarding;
	/**
	 * The proxy's public bind port — the port players connect to (default 25565).
	 * Editable per network. Backend sub-ports are auto-assigned upward from
	 * `basePort + 1`, so this is the single source of truth for the whole range.
	 */
	basePort: number;
	/** React Flow node positions, keyed by Server id (proxy + members). */
	layout: Record<string, NetworkNodePosition>;
	removed?: RemovedMember[];
	remembered?: RememberedMember[];
	/** The network is being deleted: its record goes once its backends are restored. */
	deleting?: boolean;
}

const DEFAULT_NETWORK_BASE_PORT = 25565;
export const DEFAULT_BACKEND_HOST = '127.0.0.1';
const DEFAULT_PROXY_BIND_ADDRESS = '0.0.0.0';
export const FORWARDING_SECRET_FILE = 'forwarding.secret';
export const PAPER_GLOBAL_CONFIG_RELATIVE = 'config/paper-global.yml';

/** The address:port the Velocity proxy binds to, derived from the base port. */
export const getProxyBind = (network: Pick<ManagedNetwork, 'basePort'>): string =>
	`${DEFAULT_PROXY_BIND_ADDRESS}:${network.basePort}`;

const SECRET_ALPHABET = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789';

export const generateForwardingSecret = (length = 24): string => {
	const alphabetLength = SECRET_ALPHABET.length;
	if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
		const bytes = new Uint8Array(length);
		crypto.getRandomValues(bytes);
		return Array.from(bytes, (byte) => SECRET_ALPHABET[byte % alphabetLength]).join('');
	}

	let result = '';
	for (let index = 0; index < length; index += 1) {
		result += SECRET_ALPHABET[Math.floor(Math.random() * alphabetLength)];
	}
	return result;
};

const generateNetworkId = (): string => {
	if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
		return crypto.randomUUID();
	}
	return `network-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
};

/**
 * Turn an arbitrary server name into a Velocity-safe table key (lowercase,
 * alphanumeric + dashes). Velocity server names may not contain spaces.
 */
const sanitizeNetworkAlias = (value: string): string => {
	const slug = value
		.trim()
		.toLowerCase()
		.replace(/[^a-z0-9]+/g, '-')
		.replace(/^-+|-+$/g, '');
	if (!slug) return 'server';
	// Names a config reads as something else: velocity.toml's `try` list, or a
	// YAML number or boolean in BungeeCord's config.yml.
	return /^(try|y|n|yes|no|on|off|true|false|null|\d+)$/.test(slug) ? `server-${slug}` : slug;
};

/** Ensure an alias is unique within a set of already-used aliases. */
export const uniqueNetworkAlias = (base: string, used: Set<string>): string => {
	const sanitized = sanitizeNetworkAlias(base);
	if (!used.has(sanitized)) return sanitized;
	for (let index = 2; index < 1000; index += 1) {
		const candidate = `${sanitized}-${index}`;
		if (!used.has(candidate)) return candidate;
	}
	return `${sanitized}-${Date.now()}`;
};

export const createDefaultNetwork = (name: string): ManagedNetwork => {
	const now = new Date().toISOString();
	return {
		id: generateNetworkId(),
		name: name.trim() || 'New Network',
		created_at: now,
		updated_at: now,
		proxyServerId: null,
		members: [],
		forwarding: { mode: 'modern', secret: generateForwardingSecret() },
		basePort: DEFAULT_NETWORK_BASE_PORT,
		layout: {},
	};
};

const toIsoDateString = (value?: string): string => {
	if (!value) return new Date().toISOString();
	const parsed = new Date(value);
	return Number.isNaN(parsed.getTime()) ? new Date().toISOString() : parsed.toISOString();
};

const normalizePort = (value: unknown, fallback: number): number => {
	const parsed = Number(value);
	if (!Number.isInteger(parsed) || parsed < 1 || parsed > 65535) return fallback;
	return parsed;
};

const normalizeOriginal = (value: unknown): BackendOriginal | null => {
	if (!value || typeof value !== 'object') return null;
	const original = value as Partial<BackendOriginal>;
	if (typeof original.onlineMode !== 'boolean') return null;
	return {
		onlineMode: original.onlineMode,
		serverIp: typeof original.serverIp === 'string' ? original.serverIp : '',
		port: original.port == null ? null : normalizePort(original.port, 0) || null,
	};
};

const normalizeRemoved = (value: unknown): RemovedMember[] =>
	(Array.isArray(value) ? (value as Partial<RemovedMember>[]) : []).flatMap((entry) => {
		if (!entry || typeof entry.serverId !== 'string' || !entry.serverId) return [];
		return [
			{
				serverId: entry.serverId,
				alias: typeof entry.alias === 'string' && entry.alias ? entry.alias : null,
				host: typeof entry.host === 'string' && entry.host ? entry.host : DEFAULT_BACKEND_HOST,
				port: normalizePort(entry.port, DEFAULT_NETWORK_BASE_PORT),
				original: normalizeOriginal(entry.original),
				...(entry.proxyOnly ? { proxyOnly: true } : {}),
			},
		];
	});

const normalizeRemembered = (value: unknown): RememberedMember[] =>
	(Array.isArray(value) ? (value as Partial<RememberedMember>[]) : []).flatMap((entry) => {
		if (!entry || typeof entry.serverId !== 'string' || !entry.serverId) return [];
		return [
			{
				serverId: entry.serverId,
				alias: typeof entry.alias === 'string' && entry.alias ? entry.alias : null,
				port: normalizePort(entry.port, DEFAULT_NETWORK_BASE_PORT),
				original: normalizeOriginal(entry.original),
			},
		];
	});

const normalizeMember = (member: Partial<NetworkMember>, index: number): NetworkMember | null => {
	const serverId = typeof member.serverId === 'string' ? member.serverId.trim() : '';
	if (!serverId) return null;
	return {
		serverId,
		host: typeof member.host === 'string' && member.host.trim() ? member.host.trim() : DEFAULT_BACKEND_HOST,
		port: normalizePort(member.port, DEFAULT_NETWORK_BASE_PORT + index + 1),
		inTry: member.inTry ?? true,
		tryIndex: Number.isInteger(member.tryIndex) ? Number(member.tryIndex) : index,
		...(typeof member.alias === 'string' && member.alias ? { alias: member.alias } : {}),
		...(member.original ? { original: normalizeOriginal(member.original) } : {}),
	};
};

/**
 * Each member's name in the proxy's config: the stored one, else a unique,
 * config-safe one from its server name. Members are processed in `tryIndex`
 * order so the same topology always yields the same aliases.
 */
export const buildNetworkAliasMap = (
	members: NetworkMember[],
	byId: Map<string, { name: string }>,
): Map<string, string> => {
	const used = new Set<string>(members.flatMap((member) => (member.alias ? [member.alias] : [])));
	const result = new Map<string, string>();
	const ordered = [...members].sort((left, right) => left.tryIndex - right.tryIndex);
	for (const member of ordered) {
		if (member.alias) {
			result.set(member.serverId, member.alias);
			continue;
		}
		const server = byId.get(member.serverId);
		const alias = uniqueNetworkAlias(server?.name ?? member.serverId, used);
		used.add(alias);
		result.set(member.serverId, alias);
	}
	return result;
};

/**
 * Give every member a unique, valid port. Existing valid/unique ports are kept
 * stable; missing, out-of-range, duplicate, or reserved ports are reassigned
 * sequentially from `basePort`. `reserved` lets callers exclude known ports
 * (e.g. the proxy bind port).
 */
const assignMemberPorts = (
	members: NetworkMember[],
	basePort: number,
	reserved: number[] = [],
): NetworkMember[] => {
	const used = new Set<number>(reserved.filter((port) => port >= 1 && port <= 65535));
	const result = members.map((member) => ({ ...member }));

	for (const member of result) {
		if (member.port >= 1 && member.port <= 65535 && !used.has(member.port)) {
			used.add(member.port);
		} else {
			member.port = 0;
		}
	}

	let next = Math.min(Math.max(basePort, 1), 65535);
	for (const member of result) {
		if (member.port !== 0) continue;
		while (next <= 65535 && used.has(next)) next += 1;
		member.port = next <= 65535 ? next : basePort;
		used.add(member.port);
		next += 1;
	}

	return result;
};

const normalizeLayout = (layout: unknown): Record<string, NetworkNodePosition> => {
	if (!layout || typeof layout !== 'object') return {};
	const result: Record<string, NetworkNodePosition> = {};
	for (const [key, value] of Object.entries(layout as Record<string, unknown>)) {
		if (value && typeof value === 'object') {
			const position = value as Partial<NetworkNodePosition>;
			const x = Number(position.x);
			const y = Number(position.y);
			if (Number.isFinite(x) && Number.isFinite(y)) {
				result[key] = { x, y };
			}
		}
	}
	return result;
};

export const normalizeNetwork = (network: Partial<ManagedNetwork>): ManagedNetwork => {
	const members: NetworkMember[] = [];
	(network.members ?? []).forEach((member, index) => {
		const normalized = normalizeMember(member, index);
		if (!normalized) return;
		members.push(normalized);
	});

	members.sort((left, right) => left.tryIndex - right.tryIndex);
	members.forEach((member, index) => {
		member.tryIndex = index;
	});

	const basePort = normalizePort(network.basePort, DEFAULT_NETWORK_BASE_PORT);
	// The proxy owns `basePort`; backends auto-assign from `basePort + 1` upward.
	const portedMembers = assignMemberPorts(members, basePort + 1, [basePort]);

	const secret =
		typeof network.forwarding?.secret === 'string' && network.forwarding.secret.trim()
			? network.forwarding.secret.trim()
			: generateForwardingSecret();

	const removed = normalizeRemoved(network.removed);
	const remembered = normalizeRemembered(network.remembered);

	return {
		id: typeof network.id === 'string' && network.id.trim() ? network.id.trim() : generateNetworkId(),
		name: typeof network.name === 'string' && network.name.trim() ? network.name.trim() : 'New Network',
		created_at: toIsoDateString(network.created_at),
		updated_at: toIsoDateString(network.updated_at),
		proxyServerId:
			typeof network.proxyServerId === 'string' && network.proxyServerId.trim()
				? network.proxyServerId.trim()
				: null,
		members: portedMembers,
		forwarding: { mode: 'modern', secret },
		basePort,
		layout: normalizeLayout(network.layout),
		...(removed.length > 0 ? { removed } : {}),
		...(remembered.length > 0 ? { remembered } : {}),
		...(network.deleting ? { deleting: true } : {}),
	};
};

export const normalizeNetworks = (networks: Partial<ManagedNetwork>[]): ManagedNetwork[] =>
	networks.map(normalizeNetwork);

/** All Server ids referenced by a network (proxy + members). */
export const getNetworkServerIds = (network: ManagedNetwork): string[] => {
	const ids = network.members.map((member) => member.serverId);
	if (network.proxyServerId) ids.unshift(network.proxyServerId);
	return ids;
};
