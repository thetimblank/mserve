/** Edits of a network record, and which servers may join it. All pure. */
import type { Server } from '@/data/servers';
import { isProxyProvider } from '@/lib/server-provider';
import { isLoopbackHost } from '@/lib/network-diagnostics';
import {
	createDefaultNetwork,
	DEFAULT_BACKEND_HOST,
	uniqueNetworkAlias,
	type BackendOriginal,
	type ManagedNetwork,
	type NetworkMember,
	type RememberedMember,
} from '@/lib/network-schema';
import { toRemovedMember } from './plan';
import { isPlaceholderEntry, parseHostPort, type ProxyConfig, type ProxyKind } from './proxy-config';

/** The network in which a server is a backend of a proxy that still exists. */
export const findLiveProxyNetwork = (
	serverId: string,
	networks: ManagedNetwork[],
	servers: Server[],
): ManagedNetwork | null =>
	networks.find(
		(network) =>
			!network.deleting &&
			network.members.some((member) => member.serverId === serverId) &&
			servers.some((server) => server.id === network.proxyServerId),
	) ?? null;

export type AddEligibility = { eligible: true } | { eligible: false; reason: string };

export const getAddEligibility = (
	server: Server,
	networks: ManagedNetwork[],
	servers: Server[],
): AddEligibility => {
	if (isProxyProvider(server.provider)) {
		return { eligible: false, reason: "A proxy can't sit behind another proxy." };
	}
	const other = findLiveProxyNetwork(server.id, networks, servers);
	if (other) {
		const proxy = servers.find((candidate) => candidate.id === other.proxyServerId);
		return { eligible: false, reason: `Already behind ${proxy?.name ?? 'another proxy'}.` };
	}
	return { eligible: true };
};

/** The port a joining backend gets: its own when free, else the next free one above the public port. */
export const pickBackendPort = (current: number | null, publicPort: number, taken: Set<number>): number => {
	const isFree = (port: number) => port !== publicPort && !taken.has(port);
	if (current !== null && isFree(current)) return current;
	for (let port = publicPort + 1; port <= 65535; port += 1) if (isFree(port)) return port;
	for (let port = 1025; port < publicPort; port += 1) if (isFree(port)) return port;
	return publicPort + 1;
};

export type NewMember = {
	serverId: string;
	alias: string;
	host?: string;
	port: number;
	original: BackendOriginal | null;
	inTry?: boolean;
};

/**
 * Appends a backend. One coming back to a network that still knows it keeps its
 * name there and the values from before it first joined.
 */
export const addMember = (network: ManagedNetwork, member: NewMember): ManagedNetwork => {
	const isIt = (entry: { serverId: string }) => entry.serverId === member.serverId;
	const returning = network.removed?.find(isIt) ?? network.remembered?.find(isIt);
	return {
		...network,
		removed: network.removed?.filter((entry) => !isIt(entry)),
		remembered: network.remembered?.filter((entry) => !isIt(entry)),
		members: [
			...network.members.filter((existing) => existing.serverId !== member.serverId),
			{
				serverId: member.serverId,
				alias: returning?.alias ?? member.alias,
				host: member.host ?? DEFAULT_BACKEND_HOST,
				port: member.port,
				inTry: member.inTry ?? true,
				tryIndex: network.members.length,
				original: returning ? returning.original : member.original,
			},
		],
	};
};

/**
 * The values from before a joining server was first put behind a proxy, from a
 * record that still has them (`null`: it was known, but its values weren't), or
 * `undefined` when no record does. What its files say now may be a proxy's.
 */
export const findKeptOriginal = (
	networks: ManagedNetwork[],
	servers: Server[],
	serverId: string,
): BackendOriginal | null | undefined => {
	const isIt = (entry: { serverId: string }) => entry.serverId === serverId;
	for (const network of networks) {
		const orphaned = !servers.some((server) => server.id === network.proxyServerId);
		const entry =
			network.remembered?.find(isIt) ??
			network.removed?.find(isIt) ??
			(orphaned ? network.members.find(isIt) : undefined);
		if (entry) return entry.original ?? null;
	}
	return undefined;
};

/** Takes backends out; the next plan drops their entries and restores them. */
export const removeMembers = (
	network: ManagedNetwork,
	serverIds: string[],
	aliases: Map<string, string> = new Map(),
): ManagedNetwork => {
	const leaving = network.members.filter((member) => serverIds.includes(member.serverId));
	if (leaving.length === 0) return network;
	return {
		...network,
		members: network.members.filter((member) => !serverIds.includes(member.serverId)),
		removed: [
			...(network.removed ?? []).filter((entry) => !serverIds.includes(entry.serverId)),
			...leaving.map((member) => toRemovedMember(member, aliases.get(member.serverId) ?? null)),
		],
	};
};

/** Puts the members in the order of `serverIds` (the card order, which is the try order). */
export const reorderMembers = (network: ManagedNetwork, serverIds: string[]): ManagedNetwork => ({
	...network,
	members: network.members
		.map((member) => ({ ...member, tryIndex: serverIds.indexOf(member.serverId) }))
		.sort((left, right) => left.tryIndex - right.tryIndex),
});

export const setMemberInTry = (network: ManagedNetwork, serverId: string, inTry: boolean): ManagedNetwork => ({
	...network,
	members: network.members.map((member) => (member.serverId === serverId ? { ...member, inTry } : member)),
});

export type BackendCandidate = {
	server: Server;
	port: number | null;
	serverIp: string;
};

export type ConfiguredBackend = {
	server: Server;
	alias: string;
	host: string;
	port: number;
	inTry: boolean;
};

const isThisMachine = (host: string, serverIp: string) =>
	isLoopbackHost(host) || host === '0.0.0.0' || (serverIp !== '' && host === serverIp);

/**
 * The entries of a proxy's config that are servers mserve manages, in try order
 * (those outside the try list after them). An entry that fits several servers is
 * only matched by its name.
 */
export const findConfiguredBackends = (
	kind: ProxyKind,
	config: ProxyConfig,
	candidates: BackendCandidate[],
): ConfiguredBackend[] => {
	const found: (ConfiguredBackend & { order: number })[] = [];
	const used = new Set<string>();
	for (const [index, entry] of config.servers.entries()) {
		const address = parseHostPort(entry.address);
		if (!address) continue;
		const fitting = candidates.filter(
			(candidate) =>
				!used.has(candidate.server.id) &&
				candidate.port === address.port &&
				isThisMachine(address.host, candidate.serverIp),
		);
		const named = fitting.find(
			(candidate) => uniqueNetworkAlias(candidate.server.name, new Set()) === entry.name.toLowerCase(),
		);
		// The made-up entries of a new config only count when the name fits too.
		const match = named ?? (fitting.length === 1 && !isPlaceholderEntry(kind, entry) ? fitting[0] : undefined);
		if (!match) continue;
		used.add(match.server.id);
		const tried = config.tryOrder.indexOf(entry.name);
		found.push({
			server: match.server,
			alias: entry.name,
			host: address.host,
			port: address.port,
			inTry: tried !== -1,
			order: tried !== -1 ? tried : config.tryOrder.length + index,
		});
	}
	return found.sort((left, right) => left.order - right.order).map(({ order: _order, ...backend }) => backend);
};

/** The record for a proxy that has none yet. */
export const createProxyNetwork = (
	proxy: Server,
	settings: { port: number; secret: string | null },
	backends: ConfiguredBackend[],
): ManagedNetwork => {
	const base = createDefaultNetwork(`${proxy.name} network`);
	return {
		...base,
		proxyServerId: proxy.id,
		basePort: settings.port,
		forwarding: { ...base.forwarding, secret: settings.secret?.trim() || base.forwarding.secret },
		members: backends.map(
			(backend, index): NetworkMember => ({
				serverId: backend.server.id,
				alias: backend.alias,
				host: backend.host,
				port: backend.port,
				inTry: backend.inTry,
				tryIndex: index,
				// Already behind the proxy, so its settings aren't its own.
				original: null,
			}),
		),
	};
};

/** Why this public port can't be used, or `null`. */
export const getPublicPortProblem = (
	value: string,
	network: ManagedNetwork,
	servers: Server[],
): string | null => {
	const port = Number(value);
	if (!/^\d+$/.test(value.trim()) || port < 1 || port > 65535) return 'Enter a port from 1 to 65535.';
	const clash = network.members.find((member) => member.port === port);
	if (!clash) return null;
	const server = servers.find((candidate) => candidate.id === clash.serverId);
	return `Port ${port} is used by ${server?.name ?? 'a backend'}.`;
};

export type PrunedNetwork = {
	/** `null` removes the record. */
	next: ManagedNetwork | null;
	/** Config files need writing: a server's folder was deleted. */
	sync: boolean;
};

const remember = (
	remembered: RememberedMember[] | undefined,
	left: { serverId: string; alias?: string | null; port: number; original?: BackendOriginal | null }[],
): RememberedMember[] | undefined => {
	if (left.length === 0) return remembered;
	const ids = new Set(left.map((entry) => entry.serverId));
	return [
		...(remembered ?? []).filter((entry) => !ids.has(entry.serverId)),
		...left.map(({ serverId, alias, port, original }) => ({
			serverId,
			alias: alias ?? null,
			port,
			original: original ?? null,
		})),
	];
};

/**
 * Drops references to servers that are no longer in mserve, or `null` when
 * there are none. Only a server whose folder was deleted (`wasDeleted`) has
 * config cleaned up: its proxy entry dropped, or, for a deleted proxy, its
 * backends restored. One that only left mserve (or is gone for a reason nobody
 * said) leaves the record and nothing is written, since its folder may still be
 * there and running.
 */
export const pruneNetwork = (
	network: ManagedNetwork,
	exists: (serverId: string) => boolean,
	wasDeleted: (serverId: string) => boolean,
): PrunedNetwork | null => {
	const { proxyServerId } = network;
	const proxyGone = proxyServerId !== null && !exists(proxyServerId);
	const missing = network.members.filter((member) => !exists(member.serverId));
	const unrestorable = network.removed?.filter((entry) => !entry.proxyOnly && !exists(entry.serverId)) ?? [];
	if (!proxyGone && missing.length === 0 && unrestorable.length === 0) return null;

	const deleted = missing.map((member) => member.serverId).filter(wasDeleted);
	const remembered = remember(
		network.remembered,
		[...missing, ...unrestorable].filter((entry) => !wasDeleted(entry.serverId)),
	);
	const removed = network.removed?.map((entry) => (exists(entry.serverId) ? entry : { ...entry, proxyOnly: true }));
	const present = {
		...network,
		removed,
		remembered,
		members: network.members.filter((member) => exists(member.serverId)),
	};

	if (proxyGone) {
		// Members and their old values stay, for setting the network up again.
		if (!wasDeleted(proxyServerId)) return { next: { ...present, proxyServerId: null }, sync: false };

		const emptied = removeMembers(present, present.members.map((member) => member.serverId));
		const restore = (emptied.removed ?? []).filter((entry) => !entry.proxyOnly);
		if (restore.length > 0) {
			return { next: { ...emptied, proxyServerId: null, removed: restore, deleting: true }, sync: true };
		}
		return {
			next: remembered?.length ? { ...emptied, proxyServerId: null, removed: undefined } : null,
			sync: false,
		};
	}

	// A deleted backend still has its entry to drop from the proxy.
	const left = removeMembers(
		{ ...present, members: network.members.filter((m) => exists(m.serverId) || deleted.includes(m.serverId)) },
		deleted,
	);
	const next = {
		...left,
		removed: left.removed?.map((entry) => (exists(entry.serverId) ? entry : { ...entry, proxyOnly: true })),
	};
	// With no proxy there is no entry to drop.
	if (proxyServerId === null) {
		return { next: { ...next, removed: next.removed?.filter((entry) => !entry.proxyOnly) }, sync: false };
	}
	return { next, sync: deleted.length > 0 };
};
